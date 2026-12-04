//! The credit ledger: pack credits on `organizations.credits_balance`, and one `credit_transactions` row per change.
//! From VisualCI (Apache-2.0, changed: spends belong to the organization, with no projects or open source pool). What
//! a unit of usage costs is for the product to decide: [`spend`] is the one call site it needs.

use laravel::db;

use super::credit_overrides;
use crate::billing::{CREDIT_PACK, plan_by_id};

/// Add (or, with a negative amount, take away) pack credits, recording the transaction. Returns the new balance.
///
/// # Errors
/// When there's no such organization, or on a database error.
pub async fn add_credits(
    organization_id: i64,
    amount: i64,
    kind: &str,
    reference: Option<&str>,
) -> laravel::Result<i64> {
    db::transaction(async |_| {
        let balance: i64 = db::query!(
            "UPDATE organizations SET credits_balance = credits_balance + {amount}, updated_at = now() \
             WHERE id = {organization_id} RETURNING credits_balance"
        )
        .scalar()
        .await?
        .ok_or_else(|| laravel::Error::msg(format!("no organization {organization_id}")))?;
        db::query!(
            "INSERT INTO credit_transactions (organization_id, amount, balance_after, kind, reference) \
             VALUES ({organization_id}, {amount}, {balance}, {kind}, {reference})"
        )
        .insert()
        .await?;
        Ok(balance)
    })
    .await
}

/// Credit a purchased pack once per reference (a Stripe invoice or checkout session). Returns whether it was added:
/// false when that reference was credited already.
///
/// # Errors
/// On a database error.
pub async fn add_purchased_credits(organization_id: i64, credits: i64, reference: &str) -> laravel::Result<bool> {
    let seen: Option<i64> = db::query!(
        "SELECT id FROM credit_transactions WHERE organization_id = {organization_id} AND kind = 'purchase' \
         AND reference = {reference} LIMIT 1"
    )
    .scalar()
    .await?;
    if seen.is_some() {
        return Ok(false);
    }
    // Two callers that both checked before either inserted (a reload and its `invoice.paid` webhook): the unique index
    // (`credit_transactions_purchase_once`) refuses the second, and its transaction adds nothing.
    match add_credits(organization_id, credits, "purchase", Some(reference)).await {
        Ok(_) => Ok(true),
        Err(e) if db::is_unique_violation(&e) => Ok(false),
        Err(e) => Err(e),
    }
}

/// The time, as allowances count it. `FLEETLAYER_NOW` (RFC 3339) stands in for the clock for screenshots of seeded
/// data; it's never set in production. Tests move Laravel's clock instead.
#[must_use]
pub fn now() -> laravel::time::Timestamp {
    std::env::var("FLEETLAYER_NOW").ok().and_then(|v| v.parse().ok()).unwrap_or_else(|| laravel::now().timestamp())
}

/// The start of the current calendar month, UTC: when allowances renew.
#[must_use]
pub fn month_start() -> laravel::time::Timestamp {
    use laravel::time::civil;
    let now = now();
    let Ok(today) = now.in_tz("UTC").map(|z| z.date()) else { return now };
    civil::date(today.year(), today.month(), 1).at(0, 0, 0, 0).in_tz("UTC").map_or(now, |z| z.timestamp())
}

/// The start of next month: when this month's allowance renews.
#[must_use]
pub fn renews_at() -> Option<laravel::time::Timestamp> {
    use laravel::time::ToSpan;
    month_start().in_tz("UTC").ok()?.checked_add(1.month()).ok().map(|z| z.timestamp())
}

/// "1,000,000".
#[must_use]
pub fn thousands(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

/// The plan's credits used this month.
///
/// # Errors
/// On a database error.
pub async fn used_this_month(organization_id: i64) -> laravel::Result<i64> {
    let since = month_start();
    Ok(db::query!(
        "SELECT (COALESCE(-SUM(amount), 0))::BIGINT FROM credit_transactions \
         WHERE organization_id = {organization_id} AND kind = 'usage' AND created_at >= {since}"
    )
    .scalar()
    .await?
    .unwrap_or(0))
}

/// Credits left: what's left of this month's allowance, plus pack credits.
///
/// # Errors
/// On a database error.
pub async fn credits_left(org: &crate::models::Organization) -> laravel::Result<i64> {
    let plan = plan_by_id(&org.plan);
    if plan.unlimited {
        return Ok(i64::MAX);
    }
    let allowance = credit_overrides::allowance_of(org.id, &org.plan).await?;
    Ok((allowance - used_this_month(org.id).await?).max(0) + org.credits_balance.max(0))
}

/// Whether this month's allowance and every pack credit are used up: usage stops until the month renews or
/// someone buys a pack.
///
/// # Errors
/// On a database error.
pub async fn out_of_credits(org: &crate::models::Organization) -> laravel::Result<bool> {
    let plan = plan_by_id(&org.plan);
    if plan.unlimited {
        return Ok(false);
    }
    let allowance = credit_overrides::allowance_of(org.id, &org.plan).await?;
    Ok(org.credits_balance <= 0 && used_this_month(org.id).await? >= allowance)
}

/// Why an organization can't use credits now, for an agent to act on: `None` while it has credits. The `message` is one
/// plain line an agent can pass on to its person as it is.
///
/// # Errors
/// On a database error.
pub async fn blocked(org: &crate::models::Organization, app_url: &str) -> laravel::Result<Option<serde_json::Value>> {
    if !out_of_credits(org).await? {
        return Ok(None);
    }
    let plan = plan_by_id(&org.plan);
    let allowance = credit_overrides::allowance_of(org.id, &org.plan).await?;
    let used = used_this_month(org.id).await?;
    let billing = format!("{}/{}/billing", app_url.trim_end_matches('/'), org.slug);
    let renews_at = renews_at();
    let renews = renews_at
        .map_or_else(String::new, |t| t.in_tz("UTC").map(|z| z.strftime("%-d %B %Y").to_string()).unwrap_or_default());
    let fix = |action: &str, label: &str| serde_json::json!({ "action": action, "label": label, "url": billing });
    let (fixes, what) = if plan.credit_packs {
        // Automatic packs need a card; they pause after a declined payment, and stop at the monthly limit.
        let auto = if org.stripe_customer_id.is_none() || org.auto_reload_packs == 0 {
            fix("turn_on_auto_buy", "Turn on automatic packs, with a card")
        } else if org.reloads_paused_at.is_some() {
            fix("resume_auto_buy", "Update the card and resume automatic packs")
        } else {
            fix("raise_auto_buy_limit", "Raise the monthly limit on automatic packs")
        };
        (vec![fix("buy_pack", "Buy a credit pack"), auto], "buy a credit pack or turn on automatic packs")
    } else {
        (vec![fix("upgrade", "Upgrade to Team")], "upgrade to Team")
    };
    let message = format!(
        "{} is out of Fleetlayer credits until {renews}: it has used all {} credits on the {} plan. An admin can {what} at {billing}",
        org.name,
        thousands(allowance),
        plan.name,
    );
    Ok(Some(serde_json::json!({
        "reason": "out_of_credits",
        "plan": plan.name,
        "credits_used": used,
        "credits_limit": allowance,
        "pack_credits": org.credits_balance.max(0),
        "renews_at": renews_at.map(|t| t.to_string()),
        "fixes": fixes,
        "billing_url": billing,
        "message": message,
    })))
}

/// Spend credits for usage: this month's allowance first, then pack credits (which can go below zero by one spend's
/// worth). Records one `usage` transaction for the whole amount.
///
/// # Errors
/// On a database error.
pub async fn spend(organization_id: i64, credits: i64, reference: Option<&str>) -> laravel::Result<()> {
    db::transaction(async |_| {
        let balance = take(organization_id, credits).await?;
        let amount = -credits;
        db::query!(
            "INSERT INTO credit_transactions (organization_id, amount, balance_after, kind, reference) \
             VALUES ({organization_id}, {amount}, {balance}, 'usage', {reference})"
        )
        .insert()
        .await?;
        Ok(())
    })
    .await
}

/// Take credits from the organization, inside the caller's transaction: this month's allowance, then pack credits.
/// Returns the pack balance after.
async fn take(organization_id: i64, credits: i64) -> laravel::Result<i64> {
    let plan: String = db::query!("SELECT plan FROM organizations WHERE id = {organization_id} FOR UPDATE")
        .scalar()
        .await?
        .ok_or_else(|| laravel::Error::msg(format!("no organization {organization_id}")))?;
    let allowance = credit_overrides::allowance_of(organization_id, &plan).await?;
    let plan = plan_by_id(&plan);
    // Unlimited plans never touch pack credits; the transaction still records what was used.
    let from_packs = if plan.unlimited {
        0
    } else {
        let allowance_left = (allowance - used_this_month(organization_id).await?).max(0);
        (credits - allowance_left).clamp(0, credits.max(0))
    };
    Ok(db::query!(
        "UPDATE organizations SET credits_balance = credits_balance - {from_packs}, updated_at = now() \
         WHERE id = {organization_id} RETURNING credits_balance"
    )
    .scalar()
    .await?
    .unwrap_or(0))
}

/// Automatic reloads (pack purchases) this month.
///
/// # Errors
/// On a database error.
pub async fn reloads_this_month(organization_id: i64) -> laravel::Result<i64> {
    let since = month_start();
    Ok(db::query!(
        "SELECT COUNT(*) FROM credit_transactions WHERE organization_id = {organization_id} AND kind = 'purchase' \
           AND reference LIKE 'auto-reload%' AND created_at >= {since}"
    )
    .scalar()
    .await?
    .unwrap_or(0))
}

/// The plan, this month's credits and pack credits, as the web app shows them.
/// `included_credits` is this month's allowance: the plan's, or a staff override's while it applies, which then shows
/// as `credit_override` (`credits`, `until` and the `label` the billing page shows; left out when there's none).
///
/// # Errors
/// On a database error.
pub async fn usage(org: &crate::models::Organization) -> laravel::Result<serde_json::Value> {
    let plan = plan_by_id(&org.plan);
    let used = used_this_month(org.id).await?;
    let live = credit_overrides::live(org.id).await?;
    let allowance = credit_overrides::allowance(plan.included_credits, live.as_ref());
    let mut usage = serde_json::json!({
        "plan": plan,
        "credits_this_month": used,
        "included_credits": allowance,
        "pack_credits": org.credits_balance.max(0),
        "credit_pack": CREDIT_PACK,
        "auto_reload_packs": org.auto_reload_packs,
        "reloads_this_month": reloads_this_month(org.id).await?,
        "renews_at": renews_at().map(|t| t.to_string()),
        "out_of_credits": !plan.unlimited && used >= allowance && org.credits_balance <= 0,
        "unlimited": plan.unlimited,
        "billing_problem": org.billing_problem,
        "reloads_paused": org.reloads_paused_at.is_some(),
    });
    if let Some(o) = live.filter(|_| !plan.unlimited) {
        usage["credit_override"] = o.public();
    }
    Ok(usage)
}
