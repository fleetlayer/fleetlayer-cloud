//! Metered usage and the monthly spending cap (sc-9503, design/hosted.md §7). Anything that costs by use (a hosted
//! machine's hours, snapshots, relay above its allowance) charges through [`charge`] before it's used: the account
//! service enforces the organization's cap itself, so a runaway agent can't spend past it. Each charge is recorded
//! once (`reference`), in `usage_charges`. Sending them to Stripe's usage meters comes with the first metered item.
//!
//! The cap counts a calendar month (UTC). Storage add-ons and the plan are fixed parts of the subscription, not
//! metered, so the cap doesn't count them.

use laravel::db;
use serde_json::{Value, json};

use super::Standing;
use crate::models::Organization;

/// Why a charge was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// No plan and the trial is over.
    Lapsed,
    /// It would take this month's metered usage past the cap.
    OverCap { cap_cents: i64, spent_cents: i64 },
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Lapsed => write!(f, "this organization has no plan: choose one on the billing page"),
            Self::OverCap { cap_cents, spent_cents } => write!(
                f,
                "this would go past the organization's monthly spending cap ({} of {} used): raise it on the billing \
                 page",
                dollars(*spent_cents),
                dollars(*cap_cents)
            ),
        }
    }
}

fn dollars(cents: i64) -> String {
    format!("${}.{:02}", cents / 100, cents % 100)
}

/// What a charge did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Charged {
    Recorded,
    /// The same `reference` was charged before: nothing more.
    Already,
}

/// Charge organization `org_id` `amount_cents` for `quantity` of `kind`, once per `reference`, unless it's lapsed or
/// the charge would go past its monthly cap. The check and the record happen with the organization's row locked, so
/// two charges at once can't both slip under the cap.
///
/// # Errors
/// `Ok(Err(..))` when refused; `Err` on a database error.
pub async fn charge(
    org_id: i64,
    kind: &str,
    quantity: f64,
    amount_cents: i64,
    reference: &str,
) -> laravel::Result<Result<Charged, Refused>> {
    if amount_cents < 0 || !quantity.is_finite() || quantity < 0.0 {
        return Err(laravel::Error::msg("a charge needs a finite quantity and amount, neither negative"));
    }
    db::transaction(async |tx| {
        // Locked first, then read: a charge can't slip in as the trial ends, a plan lapses or another charge lands
        // (a plain read sees the latest committed row, and nothing can change it while the lock is held)
        db::query!(tx, "SELECT id FROM organizations WHERE id = {org_id} FOR UPDATE").scalar::<i64>().await?;
        let org = Organization::find_or_fail(org_id).await?;
        let cap = org.monthly_cap_cents;
        let before = db::query!(
            tx,
            "SELECT kind, quantity::float8 AS quantity, amount_cents FROM usage_charges \
             WHERE organization_id = {org_id} AND reference = {reference}"
        )
        .select_one()
        .await?;
        if let Some(row) = before {
            // The same reference must be the same charge: a different one is a bug in the caller, never free usage
            let same = row.try_get::<String>("kind")? == kind
                && row.try_get::<i64>("amount_cents")? == amount_cents
                && (row.try_get::<f64>("quantity")? - quantity).abs() < 1e-9;
            if !same {
                return Err(laravel::Error::msg(format!("usage charge {reference} was recorded with other values")));
            }
            return Ok(Ok(Charged::Already));
        }
        if super::standing(&org, laravel::now().timestamp()) == Standing::Lapsed {
            return Ok(Err(Refused::Lapsed));
        }
        if let Some(cap) = cap {
            let spent: i64 = db::query!(
                tx,
                "SELECT COALESCE(sum(amount_cents), 0)::bigint FROM usage_charges WHERE organization_id = {org_id} \
                 AND created_at >= date_trunc('month', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC'"
            )
            .scalar::<i64>()
            .await?
            .unwrap_or(0);
            if spent.checked_add(amount_cents).is_none_or(|total| total > cap) {
                return Ok(Err(Refused::OverCap { cap_cents: cap, spent_cents: spent }));
            }
        }
        db::query!(
            tx,
            "INSERT INTO usage_charges (organization_id, kind, quantity, amount_cents, reference) \
             VALUES ({org_id}, {kind}, {quantity}::float8::numeric, {amount_cents}, {reference})"
        )
        .insert()
        .await?;
        Ok(Ok(Charged::Recorded))
    })
    .await
}

/// This calendar month's metered usage (UTC), in cents.
///
/// # Errors
/// On a database error.
pub async fn spent_this_month(org_id: i64) -> laravel::Result<i64> {
    Ok(db::query!(
        "SELECT COALESCE(sum(amount_cents), 0)::bigint FROM usage_charges \
         WHERE organization_id = {org_id} AND created_at >= date_trunc('month', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC'"
    )
    .scalar::<i64>()
    .await?
    .unwrap_or(0))
}

/// The organization's spending this month and its cap, for its billing page.
///
/// # Errors
/// On a database error.
pub async fn spending(org: &Organization) -> laravel::Result<Value> {
    Ok(json!({
        "cap_cents": org.monthly_cap_cents,
        "this_month_cents": spent_this_month(org.id).await?,
    }))
}
