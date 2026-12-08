//! The invite-only beta (sc-9501). While sign-ups are closed (`FLEETLAYER_WAITLIST=true`), someone new gets an
//! account only when they're admitted ([`admission`]):
//!
//! - **A beta invitation** that staff sent ([`invite`], from the waitlist page or `beta:invite`). Its email links to
//!   `/join?t=<token>` (in the query, never the path, which request logs record), which remembers the invitation in
//!   the browser's session and offers every way to sign in. The token works once and for [`INVITE_DAYS`] days; a
//!   resend replaces it. A pending invitation also admits its own
//!   address without the link (signing in with Google, GitHub or an emailed link that proves the address).
//! - **An organization's invitation** to one of their verified addresses or their GitHub login: a team in the beta
//!   brings its teammates. It admits only when it's for no account yet, its sender is still an admin there (as
//!   accepting needs), and its sender is staff or came in by a staff beta invitation and has admitted fewer than
//!   `FLEETLAYER_BETA_ADMISSIONS_PER_PERSON` accounts (sc-10757): no chains of invitations, and a bounded number each.
//!   Someone it can't admit goes on the waitlist marked with the organization, for staff to invite.
//!
//! Signing up claims the invitation before the account is made ([`claim`]), so one invitation makes one account even
//! when its link is open in two browsers. Joining takes the address off the waitlist (its row and its emails go, as
//! leaving does).
//! Only the token's SHA-256 is kept; the outbox's copy of the email is cleared an hour after it's sent, and an
//! invitation nobody used is deleted a week after it expires ([`prune`]).

use laravel::auth::{Auth, Authenticated};
use laravel::db;
use laravel::prelude::*;
use laravel::session::Session;
use serde_json::{Value, json};

use crate::config::HostUrls;
use crate::forge::Identity;
use crate::models::{User, token_hash};
use crate::notify::{self, Kind, To};

/// How long a beta invitation's link works.
pub const INVITE_DAYS: i32 = 14;
/// Where `/join/<token>` keeps the invitation it opened: its ID.
const SESSION_KEY: &str = "beta.invite";

pub fn routes(route: &mut Router) {
    route.get("/join", join_page);
    route.post("/api/ui/staff/waitlist/{id}/invite", staff_invite);
}

/// What admits someone new while sign-ups are closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// A beta invitation, by ID.
    Invite(i64),
    /// An organization's pending invitation, by its sender's user ID.
    OrgInvitation(i64),
}

/// The beta invitation `id` when it's still usable: pending and not expired.
async fn usable(id: i64) -> laravel::Result<bool> {
    let found: Option<i64> =
        db::query!("SELECT id FROM beta_invites WHERE id = {id} AND accepted_at IS NULL AND expires_at > now()")
            .scalar()
            .await?;
    Ok(found.is_some())
}

/// Whether someone new may have an account while sign-ups are closed, and why: the invitation the link they followed
/// opened (`bound`, else the one in this browser's session), a pending beta invitation to one of `emails` (verified
/// addresses), or an organization's pending invitation to one of `emails` or the GitHub `github_login`.
///
/// # Errors
/// On a database error.
pub async fn admission(
    emails: &[String],
    github_login: Option<&str>,
    session: Option<&Session>,
    bound: Option<i64>,
) -> laravel::Result<Option<Admission>> {
    let held = bound.or_else(|| session.and_then(|s| s.get::<i64>(SESSION_KEY)));
    if let Some(id) = held
        && usable(id).await?
    {
        return Ok(Some(Admission::Invite(id)));
    }
    // The addresses as a JSON array, read back in SQL
    let list: Vec<String> = emails.iter().map(|e| e.to_lowercase()).collect();
    let emails = serde_json::to_string(&list).unwrap_or_else(|_| "[]".into());
    if !list.is_empty() {
        let invite: Option<i64> = db::query!(
            "SELECT id FROM beta_invites WHERE lower(email) IN (SELECT jsonb_array_elements_text({emails}::jsonb)) \
             AND accepted_at IS NULL \
             AND expires_at > now() ORDER BY id LIMIT 1"
        )
        .scalar()
        .await?;
        if let Some(id) = invite {
            return Ok(Some(Admission::Invite(id)));
        }
    }
    let login = github_login.map(str::to_lowercase);
    let limit = laravel::config().section::<crate::config::SignUps>().admissions_per_person;
    let sender: Option<i64> = db::query!(
        "SELECT i.invited_by FROM invitations i JOIN users s ON s.id = i.invited_by \
         WHERE i.accepted_at IS NULL AND i.expires_at > now() AND i.for_user_id IS NULL AND ( \
           (i.email IS NOT NULL AND lower(i.email) IN (SELECT jsonb_array_elements_text({emails}::jsonb))) \
           OR (i.forge = 'github' AND {login}::text IS NOT NULL AND lower(i.login) = {login})) \
           AND (s.staff OR (EXISTS (SELECT 1 FROM memberships m WHERE m.organization_id = i.organization_id \
                                     AND m.user_id = s.id AND m.role = 'admin') \
             AND EXISTS (SELECT 1 FROM beta_invites b WHERE b.accepted_by = s.id) \
             AND s.beta_admissions < {limit})) \
         ORDER BY i.id LIMIT 1"
    )
    .scalar()
    .await?;
    Ok(sender.map(Admission::OrgInvitation))
}

/// The organization whose pending invitation names one of `emails` or the GitHub `login` but can't admit them
/// ([`admission`]), for the waitlist to say why they're waiting.
async fn waiting_invitation(emails: &[String], login: Option<&str>) -> laravel::Result<Option<String>> {
    let list: Vec<String> = emails.iter().map(|e| e.to_lowercase()).collect();
    let emails = serde_json::to_string(&list).unwrap_or_else(|_| "[]".into());
    let login = login.map(str::to_lowercase);
    db::query!(
        "SELECT o.name FROM invitations i JOIN organizations o ON o.id = i.organization_id \
         WHERE i.accepted_at IS NULL AND i.expires_at > now() AND i.for_user_id IS NULL AND ( \
           (i.email IS NOT NULL AND lower(i.email) IN (SELECT jsonb_array_elements_text({emails}::jsonb))) \
           OR (i.forge = 'github' AND {login}::text IS NOT NULL AND lower(i.login) = {login})) \
         ORDER BY i.id LIMIT 1"
    )
    .scalar()
    .await
}

/// Someone new who signs in while sign-ups are closed and isn't admitted goes on the waitlist
/// (`crate::waitlist::from_sign_in`), marked with the organization that invited them if one did.
///
/// # Errors
/// On a database error.
pub async fn to_waitlist(id: &Identity, session: &Session) -> laravel::Result<laravel::http::Response> {
    let page = crate::waitlist::from_sign_in(id, session).await?;
    let github = (id.forge == crate::forge::ForgeKind::Github).then_some(id.login.as_str());
    if let (Some(org), Some(email)) =
        (waiting_invitation(id.trusted_emails(), github).await?, id.trusted_emails().first())
    {
        let email = email.to_lowercase();
        db::query!("UPDATE waitlist SET invited_to = {org}, updated_at = now() WHERE lower(email) = {email}")
            .update()
            .await?;
    }
    Ok(page)
}

/// Someone new asked for an emailed sign-in link while sign-ups are closed and nothing admits them: when an
/// organization's invitation names their address, it goes on the waitlist (its usual confirmation email tells them
/// so), marked with that organization, as a provider sign-in does ([`to_waitlist`]). Otherwise nothing happens.
///
/// # Errors
/// On a database error.
pub async fn email_to_waitlist(email: &str, app_url: &str) -> laravel::Result<()> {
    let Some(org) = waiting_invitation(&[email.to_string()], None).await? else { return Ok(()) };
    let Ok(join) = crate::waitlist::Join::parse(Some(email), None, None, None) else { return Ok(()) };
    crate::waitlist::record(&join, app_url).await?;
    let email = email.to_lowercase();
    db::query!("UPDATE waitlist SET invited_to = {org}, updated_at = now() WHERE lower(email) = {email}")
        .update()
        .await?;
    Ok(())
}

/// Whether this sign-in would be admitted ([`admission`]), from its verified addresses and GitHub login.
///
/// # Errors
/// On a database error.
pub async fn admits(id: &Identity, session: &Session) -> laravel::Result<Option<Admission>> {
    let github = (id.forge == crate::forge::ForgeKind::Github).then_some(id.login.as_str());
    admission(id.trusted_emails(), github, Some(session), None).await
}

/// Claim what admits someone, just before their account is made: a beta invitation is marked accepted unless it was
/// claimed, or expired, meanwhile; an organization's invitation takes one of its sender's admissions unless they've
/// used them all meanwhile. Either way, `None` then: admit nobody.
///
/// # Errors
/// On a database error.
pub async fn claim(admission: Option<Admission>) -> laravel::Result<Option<Admission>> {
    match admission {
        Some(Admission::Invite(id)) => {
            let claimed: Option<i64> = db::query!(
                "UPDATE beta_invites SET accepted_at = now(), updated_at = now() \
                 WHERE id = {id} AND accepted_at IS NULL AND expires_at > now() RETURNING id"
            )
            .scalar()
            .await?;
            Ok(claimed.map(Admission::Invite))
        }
        Some(Admission::OrgInvitation(sender)) => {
            // One statement, so sign-ins at the same moment take turns on the sender's row and stop at the limit
            let limit = laravel::config().section::<crate::config::SignUps>().admissions_per_person;
            let claimed: Option<i64> = db::query!(
                "UPDATE users SET beta_admissions = beta_admissions + 1 \
                 WHERE id = {sender} AND (staff OR beta_admissions < {limit}) RETURNING id"
            )
            .scalar()
            .await?;
            Ok(claimed.map(Admission::OrgInvitation))
        }
        None => Ok(None),
    }
}

/// Give back a claim when the account couldn't be made after all.
///
/// # Errors
/// On a database error.
pub async fn release(admission: Option<Admission>) -> laravel::Result<()> {
    match admission {
        Some(Admission::Invite(id)) => {
            db::query!("UPDATE beta_invites SET accepted_at = NULL WHERE id = {id} AND accepted_by IS NULL")
                .update()
                .await?;
        }
        Some(Admission::OrgInvitation(sender)) => {
            db::query!(
                "UPDATE users SET beta_admissions = beta_admissions - 1 WHERE id = {sender} AND beta_admissions > 0"
            )
            .update()
            .await?;
        }
        None => {}
    }
    Ok(())
}

/// A new account `user_id` was admitted with a [`claim`]ed admission: the beta invitation records who it admitted and
/// loses its token, the session forgets it, and the account's address and the invitation's leave the waitlist.
///
/// # Errors
/// On a database error.
pub async fn admitted(user_id: i64, admission: Admission, session: Option<&Session>) -> laravel::Result<()> {
    if let Some(session) = session {
        session.forget(SESSION_KEY);
    }
    let mut addresses: Vec<String> =
        db::query!("SELECT lower(email) FROM users WHERE id = {user_id}").select_as::<String>().await?;
    if let Admission::OrgInvitation(sender) = admission {
        db::query!("UPDATE users SET admitted_by = {sender} WHERE id = {user_id}").update().await?;
        // Their own organization was made with the account, before this: it shares the admitter's trial too
        db::query!("UPDATE organizations SET trial_user_id = {sender} WHERE created_by = {user_id}").update().await?;
    }
    if let Admission::Invite(id) = admission {
        let email: Option<String> = db::query!(
            "UPDATE beta_invites SET accepted_by = {user_id}, accepted_at = COALESCE(accepted_at, now()), \
             token_hash = NULL, updated_at = now() WHERE id = {id} RETURNING lower(email)"
        )
        .scalar()
        .await?;
        addresses.extend(email);
    }
    for address in addresses {
        let row: Option<i64> = db::query!("SELECT id FROM waitlist WHERE lower(email) = {address}").scalar().await?;
        if let Some(row) = row {
            crate::waitlist::remove(row, &address).await?;
        }
    }
    Ok(())
}

/// What [`invite`] did.
#[derive(Debug, Clone)]
pub struct Invited {
    pub pid: String,
    pub email: String,
    pub expires_at: String,
}

/// Invite `email` to the beta, sent by `by` (staff, or `None` from the console): a new invitation, or a fresh link
/// for a pending one (the old link stops working). Refused (422) for an address that isn't one, or that an account
/// has already.
///
/// # Errors
/// Those, and database errors.
pub async fn invite(email: &str, by: Option<&User>) -> laravel::Result<Invited> {
    let email = email.trim().to_lowercase();
    if !crate::waitlist::valid_email(&email) {
        return Err(laravel::abort_with(422, format!("{email:?} isn't an email address")));
    }
    let taken: Option<i64> = db::query!("SELECT id FROM users WHERE lower(email) = {email}").scalar().await?;
    if taken.is_some() {
        return Err(laravel::abort_with(422, format!("{email} has an account already")));
    }
    let token = laravel::str::random(40);
    let (hash, pid, by_id, days) =
        (token_hash(&token), laravel::str::uuid7().to_string(), by.map(|u| u.id), INVITE_DAYS);
    let row = db::query!(
        "INSERT INTO beta_invites (pid, email, token_hash, invited_by, sends, sent_at, expires_at) \
         VALUES ({pid}::uuid, {email}, {hash}, {by_id}, 1, now(), now() + make_interval(days => {days})) \
         ON CONFLICT ((lower(email))) WHERE accepted_at IS NULL DO UPDATE SET token_hash = EXCLUDED.token_hash, \
           invited_by = COALESCE(EXCLUDED.invited_by, beta_invites.invited_by), sends = beta_invites.sends + 1, \
           sent_at = now(), expires_at = EXCLUDED.expires_at, updated_at = now() \
         RETURNING id, pid::text AS pid, sends, \
           to_char(expires_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS expires_at"
    )
    .select_one()
    .await?
    .ok_or_else(|| laravel::Error::msg("no beta invitation row"))?;
    let (id, sends): (i64, i32) = (row.try_get("id")?, row.try_get("sends")?);
    let base = laravel::config().section::<HostUrls>().app_url().to_string();
    let config = laravel::config();
    let social = config.section::<laravel::config::social::Social>();
    let forges = crate::auth::sign_in::forges(social).into_iter().map(String::from).collect();
    let kind = Kind::BetaInvite { join_url: format!("{base}/join?t={token}"), days: INVITE_DAYS, forges };
    notify::queue(&kind, To::Address(email.clone()), None, &format!("beta_invite:{id}:{sends}")).await?;
    Ok(Invited { pid: row.try_get("pid")?, email, expires_at: row.try_get("expires_at")? })
}

/// `POST /api/ui/staff/waitlist/{id}/invite` (staff): invite a confirmed waitlist address to the beta, or send it a
/// fresh link.
pub async fn staff_invite(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<String>,
) -> laravel::Result<Json<Value>> {
    if !user.staff {
        return Err(laravel::abort(404));
    }
    let pid = laravel::str::Uuid::parse_str(&id).map(|u| u.to_string()).map_err(|_| laravel::abort(404))?;
    let row = db::query!("SELECT email, confirmed_at IS NOT NULL AS confirmed FROM waitlist WHERE pid = {pid}::uuid")
        .select_one()
        .await?
        .ok_or_else(|| laravel::abort(404))?;
    if !row.try_get::<bool>("confirmed")? {
        return Err(laravel::abort_with(422, "that address isn't confirmed yet"));
    }
    let invited = invite(&row.try_get::<String>("email")?, Some(&user)).await?;
    Ok(Json(json!({ "id": invited.pid, "email": invited.email, "expires_at": invited.expires_at })))
}

#[laravel::query]
pub struct JoinQuery {
    t: Option<String>,
}

/// `GET /join?t=…`: the beta invitation's page. A usable invitation is remembered in this browser's session, and
/// the page offers every way to sign in; signing up then makes the account. Mail scanners that open the link change
/// nothing: the invitation is spent only by an account made with it.
pub async fn join_page(
    Query(q): Query<JoinQuery>,
    auth: Auth<User>,
    session: Session,
    social: laravel::config::Section<laravel::config::social::Social>,
) -> laravel::Result<laravel::http::Response> {
    if auth.user().await?.is_some() {
        return Ok(laravel::http::Response::new(Redirect::to("/")));
    }
    let token = q.t.unwrap_or_default();
    let hash = token_hash(token.trim());
    let row = if token.is_empty() || token.len() > 100 {
        None
    } else {
        db::query!(
            "SELECT id, email FROM beta_invites WHERE token_hash = {hash} AND accepted_at IS NULL AND expires_at > now()"
        )
        .select_one()
        .await?
    };
    let Some(row) = row else {
        return Ok(crate::waitlist::html_page(
            "This invitation doesn't work any more",
            "<h1>This invitation doesn't work any more</h1><p>It was used already, a newer email replaced it, or it \
             expired. Ask us for a new one at <a href=\"mailto:support@fleetlayer.ai\">support@fleetlayer.ai</a>, or \
             <a href=\"/\">join the waitlist</a>.</p>",
        )
        .with_status(404));
    };
    session.put(SESSION_KEY, row.try_get::<i64>("id")?);
    let email: String = row.try_get("email")?;
    Ok(super::sign_in::sign_in_page(
        &session,
        &social,
        "You're invited",
        &format!(
            "Welcome to the hosted Fleetlayer beta. Sign in below to make your account, or have a link emailed to {}.",
            crate::waitlist::escape(&email)
        ),
        Some(&email),
        true,
    ))
}

/// What [`prune`] removed.
#[derive(Debug, Default)]
pub struct Pruned {
    pub invites: u64,
    pub emails_cleared: u64,
}

/// Hourly, beside the waitlist's prune: invitations nobody used go a week after they expire, with their emails, and a
/// sent invitation's link is cleared from the outbox an hour after it went.
///
/// # Errors
/// On a database error.
pub async fn prune() -> laravel::Result<Pruned> {
    let gone: Vec<String> = db::query!(
        "DELETE FROM beta_invites WHERE accepted_at IS NULL AND expires_at < now() - interval '7 days' \
         RETURNING lower(email)"
    )
    .select_as::<String>()
    .await?;
    for email in &gone {
        db::query!("DELETE FROM emails WHERE kind = 'beta_invite' AND lower(recipient) = {email}").delete().await?;
    }
    let emails_cleared = db::query!(
        "UPDATE emails SET data = '{{}}'::jsonb, text_body = NULL, html_body = NULL, updated_at = now() \
         WHERE kind = 'beta_invite' AND state = 'sent' AND sent_at < now() - interval '1 hour' \
           AND (data <> '{{}}'::jsonb OR text_body IS NOT NULL OR html_body IS NOT NULL)"
    )
    .update()
    .await?;
    Ok(Pruned { invites: gone.len() as u64, emails_cleared })
}
