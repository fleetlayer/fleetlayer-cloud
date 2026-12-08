//! The waitlist's answer pages, after joining and after confirming, out of `waitlist.rs` (which is at its length
//! cap). Each says where the person stands, from the first-customer walk (sc-10784): the address a confirmation went
//! to, so a typo shows, and for someone invited or signed up already, that the waitlist isn't where they're waiting.

use laravel::db;
use laravel::session::Session;

use crate::waitlist::{escape, html_page};

/// The session key the join leaves the address under for the next page only (a flash): nothing keeps it after that.
pub const SENT_TO: &str = "waitlist_sent_to";

/// `GET /waitlist/sent`.
pub async fn sent(session: Session) -> laravel::http::Response {
    // A reload, or the honeypot's answer, has no address to name
    let to = session
        .get::<String>(SENT_TO)
        .map_or_else(|| "your address".to_string(), |email| format!("<strong>{}</strong>", escape(&email)));
    html_page(
        "Check your inbox",
        &format!(
            "<h1>Check your inbox</h1><p>We've sent a link to confirm {to}. It can take a minute to arrive, and it \
             might land in spam.</p><p class=\"muted\">Nothing there? Your address may already be on the list, or the \
             confirmation was sent a moment ago. Wrong address? <a href=\"/\">Join with another</a>.</p>"
        ),
    )
}

/// After confirming: where the person stands, which for an invited or signed-up address isn't the waitlist.
///
/// # Errors
/// On a database error.
pub async fn confirmed(email: &str) -> laravel::Result<laravel::http::Response> {
    let key = email.to_lowercase();
    let account: Option<i64> = db::query!("SELECT id FROM users WHERE lower(email) = {key}").scalar().await?;
    let invited: Option<i64> = db::query!(
        "SELECT id FROM beta_invites WHERE lower(email) = {key} AND accepted_at IS NULL AND expires_at > now()"
    )
    .scalar()
    .await?;
    let shown = escape(email);
    let (title, next) = if account.is_some() {
        ("Your address is confirmed", "You have an account already: <a href=\"/login\">sign in</a>.".to_string())
    } else if invited.is_some() {
        (
            "Your address is confirmed",
            "You're invited already: the invitation we emailed has your link to sign in.".to_string(),
        )
    } else {
        ("You're on the waitlist", "We'll email you when hosted Fleetlayer opens.".to_string())
    };
    Ok(html_page(
        title,
        &format!(
            "<h1>{title}</h1><p>Thanks: {shown} is confirmed. {next}</p>\
             <p class=\"muted\">The email we sent has a link to leave the waitlist whenever you like.</p>"
        ),
    ))
}
