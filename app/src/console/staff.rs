//! Staff commands, run in a web pod (`fleetlayer-cloud <command>`): make an account, make someone staff, add someone
//! to an organization, put an organization on a plan, delete an empty organization, set up the Stripe catalog, and
//! invite an address to the beta.
//! Each refuses clearly (an error naming what's wrong), and running one again with the same arguments changes nothing
//! more. From VisualCI (Apache-2.0, changed: `user:create` is new; the OAuth and GitHub App commands are gone).

use laravel::console::{Console, clap, command};
use laravel::db;

use crate::auth::Role;
use crate::auth::memberships::MembershipChanged;
use crate::billing::stripe::{self, Method};
use crate::models::{Organization, User};

pub(super) fn refuse(message: impl Into<String>) -> laravel::Error {
    laravel::Error::msg(message.into())
}

pub(super) async fn organization(slug: &str) -> laravel::Result<Organization> {
    Organization::query()
        .filter(Organization::slug.eq(slug))
        .first()
        .await?
        .ok_or_else(|| refuse(format!("no organization {slug}")))
}

/// The user with this email address or forge login (`octocat` or `@octocat`).
pub(super) async fn user_by(who: &str) -> laravel::Result<User> {
    let login = who.trim_start_matches('@').to_lowercase();
    let email = who.to_lowercase();
    let user: Option<Option<i64>> = db::query!(
        "SELECT COALESCE((SELECT user_id FROM identities WHERE lower(login) = {login} ORDER BY id LIMIT 1), \
           (SELECT id FROM users WHERE lower(email) = {email} LIMIT 1))"
    )
    .scalar()
    .await?;
    match user.flatten() {
        Some(id) => User::find_or_fail(id).await,
        None => Err(refuse(format!("no user with the email or forge login {who}"))),
    }
}

/// The configured Stripe key, or why there's none.
fn stripe_key(why: &str) -> laravel::Result<String> {
    laravel::config()
        .section::<crate::config::Stripe>()
        .secret_key
        .clone()
        .filter(|k| !k.is_empty())
        .ok_or_else(|| refuse(why))
}

/// `user:create --email <address> --name <name> [--staff]`: make an account while sign-ups are closed, such as the
/// team's own. The address counts as verified: signing in with GitHub, with that address verified there, then finds
/// this account. An account that exists already is left alone (and made staff, with `--staff`).
#[derive(clap::Parser)]
#[command(name = "user:create")]
pub struct UserCreate {
    /// The user's email address.
    #[arg(long)]
    email: String,
    /// Their name.
    #[arg(long)]
    name: String,
    /// Make them staff: they see the staff pages, the waitlist among them.
    #[arg(long)]
    staff: bool,
}

#[command]
impl UserCreate {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let email = self.email.trim().to_lowercase();
        if !email.contains('@') || self.name.trim().is_empty() {
            return Err(refuse("give an email address and a name"));
        }
        let existing: Option<i64> = db::query!("SELECT id FROM users WHERE lower(email) = {email}").scalar().await?;
        let staff = self.staff;
        if let Some(id) = existing {
            if staff {
                db::query!("UPDATE users SET staff = true, updated_at = now() WHERE id = {id}").update().await?;
            }
            console.line(format!("{email} has an account already{}", if staff { "; staff true" } else { "" }));
            return Ok(());
        }
        let user = laravel::model::create!(User {
            pid: laravel::str::uuid7(),
            name: self.name.trim().to_string(),
            email: email.clone(),
            email_verified_at: Some(laravel::now()),
            staff: staff,
        })
        .await?;
        crate::auth::sign_in::SignedUp { user_id: user.id, via: "console".to_string() }.dispatch().await?;
        console.line(format!("{email}: account made{}", if staff { ", staff" } else { "" }));
        Ok(())
    }
}

/// `user:set-staff --email <address> --staff <true|false>`: make a user staff, or not. Staff see the staff pages
/// (sign-ups, the waitlist, the email outbox, feedback).
#[derive(clap::Parser)]
#[command(name = "user:set-staff")]
pub struct UserSetStaff {
    /// The user's email address.
    #[arg(long)]
    email: String,
    /// `true` or `false`.
    #[arg(long, action = clap::ArgAction::Set)]
    staff: bool,
}

#[command]
impl UserSetStaff {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let (email, staff) = (self.email.trim().to_lowercase(), self.staff);
        let updated: Option<i64> = db::query!(
            "UPDATE users SET staff = {staff}, updated_at = now() WHERE lower(email) = {email} RETURNING id"
        )
        .scalar()
        .await?;
        if updated.is_none() {
            return Err(refuse(format!("no user {}", self.email)));
        }
        console.line(format!("{}: staff {staff}", self.email));
        Ok(())
    }
}

/// `org:add-member --org <slug> --user <email or forge login> [--role admin|member|read]`: add an existing user to an
/// organization, or change their role there, as staff (`memberships.source = staff`). For support. The role defaults to `member`. Someone new
/// to the organization is told, as an invitation's joiner is.
#[derive(clap::Parser)]
#[command(name = "org:add-member")]
pub struct OrgAddMember {
    /// The organization's slug.
    #[arg(long)]
    org: String,
    /// The user's email address, or a forge login (`octocat` or `@octocat`).
    #[arg(long)]
    user: String,
    /// `admin`, `member` or `read`.
    #[arg(long, default_value = "member")]
    role: String,
}

#[command]
impl OrgAddMember {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let role = Role::parse(&self.role).ok_or_else(|| refuse("role must be admin, member or read"))?;
        let org = organization(&self.org).await?;
        let user = user_by(&self.user).await?;
        let (org_id, user_id, role_name) = (org.id, user.id, role.as_str());
        let added: Option<i64> = db::query!(
            "INSERT INTO memberships (organization_id, user_id, role, source, created_at, updated_at) \
             VALUES ({org_id}, {user_id}, {role_name}, 'staff', now(), now()) \
             ON CONFLICT (organization_id, user_id) DO NOTHING RETURNING id"
        )
        .scalar()
        .await?;
        if added.is_some() {
            MembershipChanged::now(org_id, user_id, Some(role)).dispatch().await?;
        } else {
            db::query!(
                "UPDATE memberships SET role = {role_name}, source = 'staff', updated_at = now() \
                 WHERE organization_id = {org_id} AND user_id = {user_id}"
            )
            .update()
            .await?;
        }
        console.line(format!("{} is now {} of {} (staff)", user.email, role.as_str(), org.slug));
        Ok(())
    }
}

/// `org:set-plan --org <slug> --plan <staff|none>`: put one of DocSpring's own organizations on the Staff plan (never
/// billed, never offered), or take it off again. The other plans come only from a Stripe subscription.
#[derive(clap::Parser)]
#[command(name = "org:set-plan")]
pub struct OrgSetPlan {
    /// The organization's slug.
    #[arg(long)]
    org: String,
    /// `staff`, or `none`.
    #[arg(long)]
    plan: String,
}

#[command]
impl OrgSetPlan {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let plan = self.plan.clone();
        if ![crate::billing::STAFF.id, "none"].contains(&plan.as_str()) {
            return Err(refuse("plan must be staff or none; the others come from a Stripe subscription"));
        }
        let org = organization(&self.org).await?;
        if org.stripe_subscription_id.is_some() {
            return Err(refuse("this organization has a subscription: cancel it in Stripe first"));
        }
        let id = org.id;
        db::query!("UPDATE organizations SET plan = {plan}, updated_at = now() WHERE id = {id}").update().await?;
        console.line(format!("{} is on the {} plan", self.org, self.plan));
        Ok(())
    }
}

/// `org:delete --org <slug>`: delete an organization (a test or a mistake) and its Stripe customer. It refuses an
/// organization with a subscription or any Stripe invoice: those have data or money attached and need a
/// person's decision, not a command.
#[derive(clap::Parser)]
#[command(name = "org:delete")]
pub struct OrgDelete {
    /// The organization's slug.
    #[arg(long)]
    org: String,
}

#[command]
impl OrgDelete {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let slug = &self.org;
        let org = organization(slug).await?;
        let id = org.id;
        if org.stripe_subscription_id.is_some() {
            return Err(refuse(format!("{slug} has a Stripe subscription; not deleting it")));
        }
        if let Some(customer) = &org.stripe_customer_id {
            let key = stripe_key("the organization has a Stripe customer, but Stripe isn't configured")?;
            let customer_query = ("customer", customer.clone());
            let subs = stripe::get(
                &key,
                "subscriptions",
                &[customer_query.clone(), ("status", "all".into()), ("limit", "1".into())],
            )
            .await?;
            let invoices = stripe::get(&key, "invoices", &[customer_query, ("limit", "1".into())]).await?;
            let has = |v: &serde_json::Value| v["data"].as_array().is_some_and(|d| !d.is_empty());
            if has(&subs) || has(&invoices) {
                return Err(refuse(format!("{customer} has subscriptions or invoices; not deleting it")));
            }
            stripe::request(&key, Method::Delete, &format!("customers/{customer}"), &[], None).await?;
            console.line(format!("deleted Stripe customer {customer}"));
        }
        db::query!("DELETE FROM organizations WHERE id = {id}").delete().await?;
        console.line(format!("deleted organization {slug}"));
        Ok(())
    }
}

/// `stripe:setup`: create or update Fleetlayer's Stripe products, prices (each plan's monthly price) and customer
/// portal configuration, then check the webhook endpoint sends its events in the API version billing reads
/// (`stripe::API_VERSION`). The app makes the catalog the first time it needs it, so this is for checking a new Stripe
/// account, or applying a price change before anyone pays.
#[derive(clap::Parser)]
#[command(name = "stripe:setup")]
pub struct StripeSetup;

#[command]
impl StripeSetup {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let key = stripe_key("Stripe isn't configured (FLEETLAYER_STRIPE_SECRET_KEY)")?;
        let catalog = stripe::ensure_catalog(&key).await?;
        for (plan, price) in &catalog.prices {
            console.line(format!("{plan}: price {price}"));
        }
        console.line(format!("Portal configuration {}", catalog.portal_configuration));
        // The webhook endpoint is made in Stripe's dashboard: it must send its events in the version billing reads
        let endpoints = stripe::app_endpoints(&key).await?;
        let make = format!(
            "add an endpoint for https://<API host>/webhooks/stripe with API version {}, put its signing secret in \
             FLEETLAYER_STRIPE_WEBHOOK_SECRET, then delete any other",
            stripe::API_VERSION
        );
        if endpoints.is_empty() {
            return Err(refuse(format!("No webhook endpoint sends to /webhooks/stripe: {make}")));
        }
        for e in &endpoints {
            let version = e.api_version.as_deref().unwrap_or("the account's default");
            console.line(format!("Webhook endpoint {} ({}): API version {version}", e.id, e.url));
        }
        if let Some(e) = endpoints.iter().find(|e| !e.pinned()) {
            return Err(refuse(format!(
                "Webhook endpoint {} sends events in {}, and billing reads {}. Stripe can't change an endpoint's \
                 version: {make}",
                e.id,
                e.api_version.as_deref().unwrap_or("the account's default version"),
                stripe::API_VERSION
            )));
        }
        Ok(())
    }
}

/// `sentry:test`: send a test event to Sentry, to check a deploy's error reports arrive. Refused when
/// `FLEETLAYER_SENTRY_DSN` isn't set.
#[derive(clap::Parser)]
#[command(name = "sentry:test")]
pub struct SentryTest;

#[command]
impl SentryTest {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let id =
            crate::reporting::capture_test().ok_or_else(|| refuse("Sentry is off: FLEETLAYER_SENTRY_DSN isn't set"))?;
        console.line(format!("Sent test event {id}: it shows in Sentry within a minute"));
        Ok(())
    }
}

/// `beta:invite --email <address>`: invite an address to the beta while sign-ups are closed, whether or not it's on
/// the waitlist (the staff waitlist page invites from the list). Running it again sends a fresh link and the old one
/// stops working. Refused for an address that has an account.
#[derive(clap::Parser)]
#[command(name = "beta:invite")]
pub struct BetaInvite {
    /// The address to invite.
    #[arg(long)]
    email: String,
}

#[command]
impl BetaInvite {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let invited = crate::auth::beta::invite(&self.email, None).await.map_err(|e| refuse(e.to_string()))?;
        console.line(format!("{}: invited, the link works until {}", invited.email, invited.expires_at));
        Ok(())
    }
}

/// `planes:lapses`: run the hourly lapse job now (`crate::billing::lapse`): warn lapsed organizations, suspend the
/// planes whose week is up, warn before their data goes, and resume those that paid. For a step that shouldn't wait
/// for the hour, and for the end-to-end tests.
#[derive(clap::Parser)]
#[command(name = "planes:lapses")]
pub struct PlaneLapses;

#[command]
impl PlaneLapses {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        crate::billing::lapse::scheduled().await?;
        console.line("Ran the plane lapses");
        Ok(())
    }
}

/// `billing:trial-notices`: run the hourly trial emails job now (`crate::billing::notices`): tell organizations with
/// no plan that their trial ends soon, or is over. Each email still goes once per organization and trial end. For the
/// end-to-end tests, and for a run that shouldn't wait for the hour.
#[derive(clap::Parser)]
#[command(name = "billing:trial-notices")]
pub struct TrialNotices;

#[command]
impl TrialNotices {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        crate::billing::notices::scheduled().await?;
        console.line("Ran the trial notices");
        Ok(())
    }
}
