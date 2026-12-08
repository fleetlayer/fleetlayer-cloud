use laravel::model::model;
use laravel::str::Uuid;
use laravel::time::Timestamp;

/// A row of `organizations`.
#[model(table = "organizations")]
pub struct Organization {
    pub id: i64,
    pub pid: Uuid,
    pub slug: String,
    pub name: String,
    pub stripe_customer_id: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    #[default]
    pub plan: String,
    pub stripe_subscription_id: Option<String>,
    pub billing_problem: Option<String>,
    pub billing_email: Option<String>,
    pub stripe_event_at: Option<Timestamp>,
    /// The member who looks after the bill (`crate::auth::billing_owner`).
    pub billing_owner_id: Option<i64>,
    /// The end of the organization's trial (`crate::billing::TRIAL_DAYS` from its creator's sign-up).
    #[default]
    pub trial_ends_at: Timestamp,
    /// The Stripe subscription's status (`active`, `trialing`, `past_due`, `canceled`...), as its last event said.
    pub subscription_status: Option<String>,
    /// The subscription stops at the end of the period instead of renewing.
    #[default]
    pub cancel_at_period_end: bool,
    /// When the subscription renews, or stops when `cancel_at_period_end`.
    pub current_period_end: Option<Timestamp>,
    /// The most metered usage may cost in a calendar month (`crate::billing::usage`); `None` is no cap.
    pub monthly_cap_cents: Option<i64>,
    /// Storage add-ons on the subscription (`crate::billing::STORAGE_PACK` each).
    #[default]
    pub storage_packs: i32,
    /// When its subscription's payment started failing (`past_due` or `unpaid`), until it's paid or ends.
    pub payment_failing_since: Option<Timestamp>,
    /// When `crate::billing::lapse` first saw it lapsed with a hosted plane, until it's in good standing again.
    pub lapsed_at: Option<Timestamp>,
    /// The people the subscription bills for: the plan item's quantity as Stripe's last event said, while it's on the
    /// plan's current price (`crate::billing::seats`); `None` before then.
    pub seats: Option<i32>,
    /// The subscription's discount, percent off the plan (the beta's coupon), as Stripe's last event said.
    pub discount_percent: Option<f64>,
    /// When that discount ends; `None` while there's none or it never ends.
    pub discount_ends_at: Option<Timestamp>,
}

/// Paths an organization's slug can't take.
pub const RESERVED_SLUGS: &[&str] = &[
    "account",
    "api",
    "assets",
    "auth",
    "billing",
    "cli",
    "device",
    "docs",
    "github",
    "google",
    "join",
    "login",
    "mcp",
    "new",
    "settings",
    "staff",
    "status",
    "fleetlayer",
    "waitlist",
    "webhooks",
];

/// Lowercase letters, digits and dashes, at most 60, and not a reserved path.
#[must_use]
pub fn valid_slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 60
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !RESERVED_SLUGS.contains(&s)
}

/// A slug from a name: lowercase letters and digits, other runs as one dash, at most 50; `me` when nothing's left.
#[must_use]
pub fn slug_from(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let slug: String = slug.trim_matches('-').chars().take(50).collect();
    let slug = slug.trim_end_matches('-').to_string();
    if valid_slug(&slug) { slug } else { "me".to_string() }
}

impl Organization {
    /// A new user's own organization, named after them, with them as its admin and no projects yet (setting up the
    /// GitHub App makes them, sc-9027). The slug
    /// is their GitHub login's (else their email's local part), with `-2`, `-3`… when it's taken.
    ///
    /// # Errors
    /// On a database error, or when the first hundred slugs are taken.
    pub async fn create_personal(user: &crate::models::User) -> laravel::Result<Self> {
        let user_id = user.id;
        let login: Option<String> = laravel::db::query!(
            "SELECT login FROM identities WHERE user_id = {user_id} AND forge = 'github' ORDER BY id LIMIT 1"
        )
        .scalar()
        .await?;
        let base = slug_from(login.as_deref().unwrap_or_else(|| user.email.split('@').next().unwrap_or("")));
        for n in 1..=100 {
            let slug = if n == 1 { base.clone() } else { format!("{base}-{n}") };
            let taken = Self::query().filter(Self::slug.eq(slug.as_str())).exists().await?;
            if taken {
                continue;
            }
            let name = user.name.clone();
            let made = laravel::db::transaction(async |_| {
                let org = laravel::model::create!(Self {
                    pid: laravel::str::uuid7(),
                    slug: slug.as_str(),
                    name: name.as_str()
                })
                .await?;
                laravel::model::create!(crate::models::Membership {
                    organization_id: org.id,
                    user_id: user_id,
                    role: "admin",
                    source: "created",
                })
                .await?;
                let org_id = org.id;
                laravel::db::query!("UPDATE users SET personal_organization_id = {org_id} WHERE id = {user_id}")
                    .update()
                    .await?;
                let days = crate::billing::TRIAL_DAYS;
                laravel::db::query!(
                    "UPDATE organizations o SET billing_owner_id = u.id, created_by = u.id, \
                       trial_user_id = COALESCE(u.admitted_by, u.id), \
                       trial_ends_at = u.created_at + make_interval(days => {days}) \
                     FROM users u WHERE o.id = {org_id} AND u.id = {user_id}"
                )
                .update()
                .await?;
                Ok(org)
            })
            .await;
            // Another sign-up took the slug between the check and the insert: try the next one.
            match made {
                Ok(made) => return Ok(made),
                Err(e) if laravel::db::is_unique_violation(&e) => {}
                Err(e) => return Err(e),
            }
        }
        Err(laravel::Error::msg("no free organization slug"))
    }
}
