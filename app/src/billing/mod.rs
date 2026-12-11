//! Billing for hosted Fleetlayer (sc-9503, sc-9579, `docs/design.md`, "Accounts, organizations and billing"): the plan,
//! each organization's trial, and where it stands. Stripe's settings, routes and webhook are below. From VisualCI
//! (Apache-2.0, changed: one per-person plan for hosted Fleetlayer with a trial and no free plan, in place of credits
//! and credit packs).
//!
//! - **The plan** (Nathan's decision, sc-9579): one plan, [`CLOUD`], priced per person a month, with every feature.
//!   Every member counts as a person, read-only members too. The subscription's quantity follows the organization's
//!   member count (`seats`), prorated by Stripe. Staff is DocSpring's own, never offered.
//! - **The beta:** while sign-ups are closed (the invite-only beta), Checkout applies [`BETA_COUPON`]: half price on
//!   the plan for its first 12 months.
//! - **Storage:** [`CLOUD`]'s storage per person, pooled across the organization, plus [`STORAGE_PACK`]s.
//! - **Trial:** an organization starts with a trial ending [`TRIAL_DAYS`] after its creator signed up, with no card.
//!   It's the person's trial, not each organization's: one made later shares the same end, so making organizations
//!   doesn't make trials. Subscribing during it starts the subscription with the trial's remaining days, so nothing
//!   is charged before it ends. Renting a hosted machine always needs a card (design §10).
//! - **Stopping charges:** the billing owner (or an admin) cancels renewal with the account's login alone, even with
//!   every device key lost (design §2); anything destructive needs a device signature (sc-9504).
//!
//! Solo, Team and Company were the placeholders before: an organization or a Stripe price still naming one counts as
//! [`CLOUD`] ([`LEGACY_PLANS`]), and the seat sync moves such a subscription onto [`CLOUD`]'s price.

use laravel::db;
use laravel::time::Timestamp;
use serde_json::{Value, json};

use crate::models::Organization;

pub mod lapse;
pub mod notices;
pub mod orphans;
pub mod routes;
pub mod seats;
pub mod stripe;
pub mod usage;
pub mod webhook;

/// How long a person's trial lasts, from their sign-up.
pub const TRIAL_DAYS: i32 = 14;

/// Whether the prices are Nathan's real ones (sc-9579, decided 8 Dec 2026). The app shows prices only once they're
/// decided or with a test key, and Checkout refuses a live key until then.
pub const PRICES_DECIDED: bool = true;

/// A plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Plan {
    pub id: &'static str,
    pub name: &'static str,
    /// US cents per person a month.
    pub price_cents: i64,
    /// What it's for, in a line.
    pub summary: &'static str,
    /// Sync and backup storage included per person, in GB, pooled across the organization.
    pub storage_gb: i64,
}

/// A storage add-on: more sync and backup storage on top of the plan's, a quantity on the subscription.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct StoragePack {
    pub gb: i64,
    /// US cents a month.
    pub price_cents: i64,
}

pub const STORAGE_PACK: StoragePack = StoragePack { gb: 50, price_cents: 500 };

/// Most storage packs an organization can add here; more is a conversation with support.
pub const MAX_STORAGE_PACKS: i32 = 40;

/// The one plan: $20 per person a month, every feature.
pub const CLOUD: Plan = Plan {
    id: "cloud",
    name: "Fleetlayer Cloud",
    price_cents: 2_000,
    summary: "Every feature, for everyone in the organization.",
    storage_gb: 10,
};
/// DocSpring's own organizations: free, and never offered.
pub const STAFF: Plan =
    Plan { id: "staff", name: "Staff", price_cents: 0, summary: "DocSpring's own.", storage_gb: 1_000 };

/// The plans anyone can choose.
pub const PLANS: &[Plan] = &[CLOUD];

/// The placeholder plans from before the prices were decided: they count as [`CLOUD`].
pub const LEGACY_PLANS: &[&str] = &["solo", "team", "company"];

/// The beta's discount: a Stripe coupon on the plan (not storage), half price for its first 12 months.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coupon {
    pub id: &'static str,
    pub name: &'static str,
    pub percent_off: f64,
    pub months: i64,
}

/// Half price rather than $10 off: Stripe takes an amount off each invoice once, not per person, while a percentage
/// follows the quantity and its prorations. It's limited to the plan's product, so storage packs stay full price.
pub const BETA_COUPON: Coupon =
    Coupon { id: "fleetlayer_beta", name: "Fleetlayer beta: half price for 12 months", percent_off: 50.0, months: 12 };

/// The plan with this id, if it's one anyone can choose or Staff (a legacy id is [`CLOUD`]).
#[must_use]
pub fn plan_by_id(id: &str) -> Option<Plan> {
    if LEGACY_PLANS.contains(&id) {
        return Some(CLOUD);
    }
    PLANS.iter().chain([&STAFF]).find(|p| p.id == id).copied()
}

/// Whether the invite-only beta is on (sign-ups closed): Checkout then applies [`BETA_COUPON`].
#[must_use]
pub fn beta() -> bool {
    laravel::config().section::<crate::config::SignUps>().closed()
}

/// Whether a subscription with this Stripe status still exists for billing: it charges, or will once its card is fixed.
/// Incomplete (never paid), expired and cancelled ones don't count: a new Checkout may replace them.
#[must_use]
pub fn live_status(status: Option<&str>) -> bool {
    matches!(status, Some("active" | "trialing" | "past_due" | "unpaid"))
}

/// Where an organization stands with billing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// DocSpring's own: never billed.
    Staff,
    /// A subscription that's paid up (or in the trial days it started with).
    Active,
    /// A subscription whose last payment failed: Stripe keeps retrying; it still works meanwhile. Once Stripe gives
    /// up (`unpaid`), it's lapsed unless the trial is still on.
    PastDue,
    /// No subscription, within the trial.
    Trial,
    /// No subscription, and the trial is over: it needs a plan before anything new starts.
    Lapsed,
}

impl Standing {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Staff => "staff",
            Self::Active => "active",
            Self::PastDue => "past_due",
            Self::Trial => "trial",
            Self::Lapsed => "lapsed",
        }
    }

    /// Whether it may start new paid things (a plane, a machine): anything but lapsed.
    #[must_use]
    pub fn in_good_standing(self) -> bool {
        self != Self::Lapsed
    }
}

/// When `org`'s failing payment stops counting as paid up: `FLEETLAYER_PAST_DUE_DAYS` after the first failure.
fn payment_due_by(org: &Organization) -> Option<Timestamp> {
    let days = laravel::config().section::<crate::config::Stripe>().past_due_days;
    org.payment_failing_since.map(|since| since + laravel::time::SignedDuration::from_hours(24 * days))
}

/// Whether `org`'s payment has been failing for longer than `FLEETLAYER_PAST_DUE_DAYS` at `now`.
fn past_due_too_long(org: &Organization, now: Timestamp) -> bool {
    payment_due_by(org).is_some_and(|by| by <= now)
}

/// Organization `org`'s standing at `now`.
#[must_use]
pub fn standing(org: &Organization, now: Timestamp) -> Standing {
    if org.plan == STAFF.id {
        return Standing::Staff;
    }
    match org.subscription_status.as_deref() {
        Some("active" | "trialing") if org.stripe_subscription_id.is_some() => Standing::Active,
        // Paid up while Stripe retries, for `FLEETLAYER_PAST_DUE_DAYS` from the first failure (sc-10760)
        Some("past_due") if org.stripe_subscription_id.is_some() && !past_due_too_long(org, now) => Standing::PastDue,
        _ if org.trial_ends_at > now => Standing::Trial,
        _ => Standing::Lapsed,
    }
}

/// The organization that has the trial's hosted plane, when organization `org_id` is in its trial and that trial has
/// one already: one plane per trial, not per organization (sc-10757). A trial is a person's
/// (`organizations.trial_user_id`): their own organizations' and those of the people their invitations admitted. Any
/// organization sharing it and still in its trial counts, this one included, and so does a plane deleted after it was
/// sent to the provisioner, so deleting and asking again gives nothing. A subscription lifts it for that organization.
///
/// Runs in the caller's transaction and locks the trial's person first, so requests from two organizations sharing it
/// take turns, and the second sees the first's plane.
///
/// # Errors
/// On a database error.
pub async fn trial_plane_elsewhere(tx: &mut db::AnyTransaction<'_>, org_id: i64) -> laravel::Result<Option<String>> {
    // An organization with no trial recorded (made outside the app) counts as its billing owner's, else its own
    let trial: Option<i64> = db::query!(
        tx,
        "SELECT u.id FROM users u JOIN organizations o ON u.id = COALESCE(o.trial_user_id, o.billing_owner_id) \
         WHERE o.id = {org_id} FOR UPDATE OF u"
    )
    .scalar()
    .await?;
    db::query!(
        tx,
        "SELECT o.name FROM planes p JOIN organizations o ON o.id = p.organization_id \
         WHERE (p.deleted_at IS NULL OR p.sent_at IS NOT NULL) AND o.plan <> 'staff' \
           AND NOT (o.stripe_subscription_id IS NOT NULL AND o.subscription_status IN ('active', 'trialing', 'past_due')) \
           AND (o.id = {org_id} OR COALESCE(o.trial_user_id, o.billing_owner_id) = {trial}) \
         ORDER BY p.id LIMIT 1"
    )
    .scalar()
    .await
}

fn iso(t: Timestamp) -> String {
    t.strftime("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// How many people organization `org_id` pays for: every member, read-only members too, but not DocSpring's staff, who
/// join a customer's organization only to help.
///
/// # Errors
/// On a database error.
pub async fn people(org_id: i64) -> laravel::Result<i64> {
    Ok(db::query!(
        "SELECT count(*) FROM memberships m JOIN users u ON u.id = m.user_id \
         WHERE m.organization_id = {org_id} AND NOT u.staff"
    )
    .scalar::<i64>()
    .await?
    .unwrap_or(0))
}

/// The organization's plan and standing, as its pages show them.
///
/// # Errors
/// On a database error.
pub async fn summary(org: &Organization) -> laravel::Result<Value> {
    let standing = standing(org, laravel::now().timestamp());
    let plan =
        plan_by_id(&org.plan).filter(|_| matches!(standing, Standing::Staff | Standing::Active | Standing::PastDue));
    let people = people(org.id).await?;
    // Each person brings the plan's storage, pooled; the trial has it too, a lapsed organization none
    let included_gb = match standing {
        Standing::Staff => STAFF.storage_gb,
        Standing::Lapsed => 0,
        _ => CLOUD.storage_gb * people.max(1),
    };
    Ok(json!({
        "plan": plan.map(|p| json!({ "id": p.id, "name": p.name })),
        "standing": standing.as_str(),
        // Why a lapsed organization has no plan: its trial ended (`trial`), its subscription ended (`ended`), or a
        // payment wasn't made in time and the subscription, still live in Stripe, waits for it (`unpaid`)
        "lapsed": (standing == Standing::Lapsed).then(|| match (&org.stripe_subscription_id, org.subscription_status.as_deref()) {
            (Some(_), status) if live_status(status) => "unpaid",
            (Some(_), _) => "ended",
            (None, _) => "trial",
        }),
        "people": people,
        // The quantity Stripe bills, once the subscription's events report it, and its discount while it lasts
        "seats": org.seats,
        "discount": org.discount_percent.filter(|_| org.discount_ends_at.is_none_or(|end| end > laravel::now().timestamp()))
            .map(|p| json!({ "percent_off": p, "ends_at": org.discount_ends_at.map(iso) })),
        "trial_ends_at": iso(org.trial_ends_at),
        "renews_at": org.current_period_end.map(iso),
        // A subscription in Stripe's own trial days (one started during our trial): first charged at `renews_at`
        "trialing": org.subscription_status.as_deref() == Some("trialing"),
        "cancel_at_period_end": org.cancel_at_period_end,
        "billing_problem": org.billing_problem,
        // While a payment fails: when the organization lapses unless it's paid
        "payment_due_by": payment_due_by(org).filter(|_| standing == Standing::PastDue).map(iso),
        // Sync and backup storage: the plan's per person, plus the add-ons
        "storage": {
            "included_gb": included_gb,
            "per_person_gb": CLOUD.storage_gb,
            "packs": org.storage_packs,
            "pack_gb": STORAGE_PACK.gb,
            // Packs count only while the subscription does
            "total_gb": if standing == Standing::Lapsed { 0 } else { included_gb + i64::from(org.storage_packs) * STORAGE_PACK.gb },
        },
        "monthly_cap_cents": org.monthly_cap_cents,
    }))
}

use crate::config::Stripe;

impl Stripe {
    /// Whether the secret key is a live one (`sk_live_`, `rk_live_`); `None` without a key.
    #[must_use]
    pub fn live(&self) -> Option<bool> {
        let key = self.secret_key.as_deref().map(str::trim).filter(|k| !k.is_empty())?;
        Some(key.starts_with("sk_live_") || key.starts_with("rk_live_"))
    }

    /// Whether the plans can be sold: a key, and real prices or a test key.
    #[must_use]
    pub fn can_sell(&self) -> bool {
        match self.live() {
            None => false,
            Some(live) => PRICES_DECIDED || !live,
        }
    }
}

/// Stripe's API.
pub const API: &str = "https://api.stripe.com/v1";

impl Stripe {
    /// The stand-in `FLEETLAYER_STRIPE_API_URL` names, if set.
    fn stand_in(&self) -> Option<&str> {
        self.api_url.as_deref().map(str::trim).filter(|u| !u.is_empty())
    }

    /// Where every API call goes: Stripe's API, or in development, with a test key, the end-to-end tests' stand-in.
    #[must_use]
    pub fn api(&self, env: &laravel::config::app::Environment) -> &str {
        match self.stand_in() {
            Some(url) if crate::development::development(env) && self.live() != Some(true) => url.trim_end_matches('/'),
            _ => API,
        }
    }

    /// At boot: `FLEETLAYER_STRIPE_API_URL` runs only in development, and never with a live key, which would go to it.
    ///
    /// # Errors
    /// When it's set anywhere else, or beside a live key.
    pub fn check_stand_in(&self, env: &laravel::config::app::Environment) -> laravel::Result<()> {
        crate::development::development_only(
            "FLEETLAYER_STRIPE_API_URL",
            self.api_url.as_deref(),
            env,
            "every Stripe call, with the secret key, would go there instead of Stripe",
        )?;
        if self.stand_in().is_some() && self.live() == Some(true) {
            return Err(laravel::Error::msg(
                "FLEETLAYER_STRIPE_API_URL is set beside a live Stripe key: the key would go to the stand-in. Use a test \
                 key (sk_test_) with it, or remove it.",
            ));
        }
        Ok(())
    }
}

/// At boot: production never runs on a test key (`sk_test_`, `rk_test_`), which would take no real payments while
/// granting real plans. (Production can't start without the key and the webhook secret at all: `config::Stripe`.)
///
/// # Errors
/// In production, when the key isn't a live one.
pub fn check(stripe: &Stripe, env: &laravel::config::app::Environment) -> laravel::Result<()> {
    stripe.check_stand_in(env)?;
    if env.is_production() && stripe.live() == Some(false) {
        return Err(laravel::Error::msg(
            "FLEETLAYER_STRIPE_SECRET_KEY is a test key; production needs a live one (sk_live_ or rk_live_)",
        ));
    }
    Ok(())
}
