//! The waitlist's answer pages, after joining and after confirming, out of `waitlist.rs` (which is at its length
//! cap). Each says where the person stands, from the first-customer walk (sc-10784): the address a confirmation went
//! to, so a typo shows, and for someone invited or signed up already, that the waitlist isn't where they're waiting.
//! The confirmed page also asks who it's for, how they run their agents and for a handle, all optional, which
//! fleetlayer.ai's one-step form may not ask ([`crate::waitlist_join`]): saved against the confirmed address by its link's token.

use laravel::db;
use laravel::prelude::*;
use laravel::session::Session;

use crate::waitlist::{by_token, clean, escape, gone, html_page};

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

/// After confirming: where the person stands, which for an invited or signed-up address isn't the waitlist. Someone
/// waiting, who came by a link (`survey`: the session and the link's token), gets the survey too.
///
/// # Errors
/// On a database error.
pub async fn confirmed(email: &str, survey: Option<(&Session, &str)>) -> laravel::Result<laravel::http::Response> {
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
    let form = match survey.filter(|_| account.is_none() && invited.is_none()) {
        Some((session, token)) => survey_form(session, token, &key).await?,
        None => String::new(),
    };
    Ok(html_page(
        title,
        &format!(
            "<h1>{title}</h1><p>Thanks: {shown} is confirmed. {next}</p>{form}\
             <p class=\"muted\">The email we sent has a link to leave the waitlist whenever you like.</p>"
        ),
    ))
}

/// The optional questions, with what the address told us already.
async fn survey_form(session: &Session, token: &str, email: &str) -> laravel::Result<String> {
    let row =
        db::query!("SELECT use_case, note, handle FROM waitlist WHERE lower(email) = {email}").select_one().await?;
    let (use_case, note, handle): (Option<String>, Option<String>, Option<String>) = match row {
        Some(r) => (r.try_get("use_case")?, r.try_get("note")?, r.try_get("handle")?),
        None => (None, None, None),
    };
    let checked = |want: &str| if use_case.as_deref() == Some(want) { " checked" } else { "" };
    Ok(format!(
        "<form method=\"post\" action=\"/waitlist/about\" class=\"form\">\
           <input type=\"hidden\" name=\"_token\" value=\"{csrf}\"><input type=\"hidden\" name=\"t\" value=\"{token}\">\
           <fieldset><legend>Who's it for? <span class=\"optional\">Optional</span></legend>\
             <label class=\"choice\"><input type=\"radio\" name=\"for\" value=\"own\"{own}> My own agents</label>\
             <label class=\"choice\"><input type=\"radio\" name=\"for\" value=\"team\"{team}> My team's agents</label>\
           </fieldset>\
           <label for=\"note\">How do you run your agents today? <span class=\"optional\">Optional</span></label>\
           <textarea id=\"note\" name=\"note\" rows=\"3\" maxlength=\"1000\" \
             placeholder=\"6 Claude Code sessions in tmux on a home server, Codex on my laptop\">{note}</textarea>\
           <label for=\"handle\">GitHub or X handle <span class=\"optional\">Optional</span></label>\
           <input id=\"handle\" name=\"handle\" type=\"text\" maxlength=\"100\" autocomplete=\"off\" \
             placeholder=\"@yourname\" value=\"{handle}\">\
           <button type=\"submit\" class=\"btn\">Save</button>\
         </form>",
        csrf = escape(&session.token()),
        token = escape(token),
        own = checked("own"),
        team = checked("team"),
        note = escape(note.as_deref().unwrap_or_default()),
        handle = escape(handle.as_deref().unwrap_or_default()),
    ))
}

#[laravel::input]
#[validate(anyone)]
pub struct AboutInput {
    t: Option<String>,
    #[serde(rename = "for")]
    use_case: Option<String>,
    note: Option<String>,
    handle: Option<String>,
}

/// `POST /waitlist/about`: the survey's answers, for a confirmed address. An empty note or handle clears the one
/// kept; no choice of who it's for leaves the one the homepage sent, since the radios can't be unticked.
///
/// # Errors
/// On a database error.
pub async fn about(Valid(p): Valid<AboutInput>) -> laravel::Result<laravel::http::Response> {
    let Some((id, _, true)) = by_token(p.t.as_deref()).await? else { return Ok(gone()) };
    let (note, handle) = (clean(p.note.as_deref(), 1000), clean(p.handle.as_deref(), 100));
    let use_case = match p.use_case.as_deref().map(str::trim) {
        Some("own") => Some("own"),
        Some("team") => Some("team"),
        _ => None,
    };
    db::query!(
        "UPDATE waitlist SET use_case = COALESCE({use_case}, use_case), note = {note}, handle = {handle}, \
         updated_at = now() WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(html_page(
        "Thanks for telling us",
        "<h1>Thanks for telling us</h1><p>It helps us build hosted Fleetlayer for the way you work. We'll email you \
         when it opens.</p><p class=\"muted\">The email we sent has a link to leave the waitlist and delete everything \
         we keep about you.</p>",
    ))
}
