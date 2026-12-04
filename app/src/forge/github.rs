//! GitHub, as a sign-in sees it. Laravel's social login does the OAuth dance and hands over the person's token; with
//! it, [`sign_in`] reads every verified email address. Starting from VisualCI's (Apache-2.0, changed: the
//! installations and repositories are gone).

use laravel::http::client;
use serde::Deserialize;

use super::{ForgeKind, Identity, SignIn};

/// Everything a GitHub sign-in learns, from the profile Laravel's social login fetched and the person's token.
///
/// # Errors
/// When GitHub can't be reached or refuses.
pub async fn sign_in(profile: &laravel::auth::social::User) -> laravel::Result<SignIn> {
    let token = profile.token.access.as_str();
    // The GitHub username: the profile's nickname, or the `/user` payload's `login`
    let login =
        profile.nickname.clone().or_else(|| profile.raw["login"].as_str().map(str::to_string)).unwrap_or_default();
    Ok(SignIn {
        identity: Identity {
            forge: ForgeKind::Github,
            id: profile.id.clone(),
            login,
            name: profile.name.clone(),
            avatar_url: profile.avatar.clone(),
            verified_emails: verified_emails(token).await?,
            site: String::new(),
        },
    })
}

/// The person's verified addresses, primary first, lowercased.
async fn verified_emails(token: &str) -> laravel::Result<Vec<String>> {
    #[derive(Deserialize)]
    struct Email {
        email: String,
        primary: bool,
        verified: bool,
    }
    let response = client::get(format!("{}/user/emails", super::github_api())).token(token).accept_json().await?;
    if !response.successful() {
        // Without the email scope the list isn't readable: the sign-in still works, with no verified address
        return Ok(Vec::new());
    }
    let mut emails: Vec<Email> = response.json().unwrap_or_default();
    emails.retain(|e| e.verified);
    emails.sort_by_key(|e| !e.primary);
    Ok(emails.into_iter().map(|e| e.email.to_lowercase()).collect())
}
