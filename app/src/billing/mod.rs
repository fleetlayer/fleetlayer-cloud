//! Billing for hosted Fleetlayer (sc-9503, design/hosted.md §7): the plans, each organization's trial, and where it
//! stands. Stripe's settings, routes and webhook are below. From VisualCI (Apache-2.0, changed: plans for hosted
//! Fleetlayer with a trial and no free plan, in place of credits and credit packs).
//!
//! - **Plans:** Solo, Team and Company, each a monthly Stripe subscription; Staff is DocSpring's own, never offered.
//!   Their prices aren't decided yet (Nathan's, decision 14): until [`PRICES_DECIDED`], the amounts here are
//!   placeholders, shown and sold only in Stripe's test mode, and Checkout refuses with a live key.
//! - **Trial:** an organization starts with a trial ending [`TRIAL_DAYS`] after its creator signed up, with no card.
//!   It's the person's trial, not each organization's: one made later shares the same end, so making organizations
//!   doesn't make trials. Subscribing during it starts the subscription with the trial's remaining days, so nothing
//!   is charged before it ends. Renting a hosted machine always needs a card (design §10).
//! - **Stopping charges:** the billing owner (or an admin) cancels renewal with the account's login alone, even with
//!   every device key lost (design §2); anything destructive needs a device signature (sc-9504).

use laravel::db;
use laravel::time::Timestamp;
use serde_json::{Value, json};

use crate::models::Organization;

pub mod lapse;
pub mod notices;
pub mod orphans;
pub mod routes;
pub mod stripe;
pub mod usage;
pub mod webhook;

/// How long a person's trial lasts, from their sign-up.
pub const TRIAL_DAYS: i32 = 14;

/// Whether the plans' prices are Nathan's real ones (sc-9579). Until then they're placeholders: the app shows no
/// price with a live Stripe key, and Checkout refuses one.
pub const PRICES_DECIDED: bool = false;

/// A plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Plan {
    pub id: &'static str,
    pub name: &'static str,
    /// US cents a month (a placeholder until [`PRICES_DECIDED`]).
    pub price_cents: i64,
    /// What it's for, in a line.
    pub summary: &'static str,
    /// Sync and backup storage included, in GB (a placeholder until [`PRICES_DECIDED`]; Nathan's starting figure for
    /// the base plan is about 10 GB, decision 18).
    pub storage_gb: i64,
}

/// A storage add-on: more sync and backup storage on top of the plan's, a quantity on the subscription.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub struct StoragePack {
    pub gb: i64,
    /// US cents a month (a placeholder until [`PRICES_DECIDED`]).
    pub price_cents: i64,
}

pub const STORAGE_PACK: StoragePack = StoragePack { gb: 50, price_cents: 500 };

/// Most storage packs an organization can add here; more is a conversation with support.
pub const MAX_STORAGE_PACKS: i32 = 40;

pub const SOLO: Plan =
    Plan { id: "solo", name: "Solo", price_cents: 2_000, summary: "One person and their machines.", storage_gb: 10 };
pub const TEAM: Plan = Plan {
    id: "team",
    name: "Team",
    price_cents: 5_000,
    summary: "People and teams, shared sessions, and a longer audit history.",
    storage_gb: 50,
};
pub const COMPANY: Plan = Plan {
    id: "company",
    name: "Company",
    price_cents: 25_000,
    summary: "Your own identity provider on sign-in, a dedicated machine for your plane, the longest audit history.",
    storage_gb: 200,
};
/// DocSpring's own organizations: free, and never offered.
pub const STAFF: Plan =
    Plan { id: "staff", name: "Staff", price_cents: 0, summary: "DocSpring's own.", storage_gb: 1_000 };

/// The plans anyone can choose.
pub const PLANS: &[Plan] = &[SOLO, TEAM, COMPANY];

/// The plan with this id, if it's one anyone can choose or Staff.
#[must_use]
pub fn plan_by_id(id: &str) -> Option<Plan> {
    PLANS.iter().chain([&STAFF]).find(|p| p.id == id).copied()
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

/// The organization's plan and standing, as its pages show them.
#[must_use]
pub fn summary(org: &Organization) -> Value {
    let standing = standing(org, laravel::now().timestamp());
    let plan =
        plan_by_id(&org.plan).filter(|_| matches!(standing, Standing::Staff | Standing::Active | Standing::PastDue));
    // The trial has the base plan's storage; a lapsed organization has none
    let included_gb = match standing {
        Standing::Trial => SOLO.storage_gb,
        Standing::Lapsed => 0,
        _ => plan.map_or(0, |p| p.storage_gb),
    };
    json!({
        "plan": plan.map(|p| json!({ "id": p.id, "name": p.name })),
        "standing": standing.as_str(),
        "trial_ends_at": iso(org.trial_ends_at),
        "renews_at": org.current_period_end.map(iso),
        // A subscription in Stripe's own trial days (one started during our trial): first charged at `renews_at`
        "trialing": org.subscription_status.as_deref() == Some("trialing"),
        "cancel_at_period_end": org.cancel_at_period_end,
        "billing_problem": org.billing_problem,
        // While a payment fails: when the organization lapses unless it's paid
        "payment_due_by": payment_due_by(org).filter(|_| standing == Standing::PastDue).map(iso),
        // Sync and backup storage: the plan's, plus the add-ons
        "storage": {
            "included_gb": included_gb,
            "packs": org.storage_packs,
            "pack_gb": STORAGE_PACK.gb,
            // Packs count only while the subscription does
            "total_gb": if standing == Standing::Lapsed { 0 } else { included_gb + i64::from(org.storage_packs) * STORAGE_PACK.gb },
        },
        "monthly_cap_cents": org.monthly_cap_cents,
    })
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
