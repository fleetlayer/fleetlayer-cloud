//! Google, as a sign-in sees it. Laravel's social login does the OpenID Connect dance and checks the ID token's issuer;
//! the profile's address counts only when Google says it's verified.

use super::{ForgeKind, Identity, SignIn};

/// Everything a Google sign-in learns, from the profile Laravel's social login read from the ID token.
#[must_use]
pub fn sign_in(profile: &laravel::auth::social::User) -> SignIn {
    let verified: Vec<String> = profile.verified_email().map(str::to_lowercase).into_iter().collect();
    SignIn {
        identity: Identity {
            forge: ForgeKind::Google,
            id: profile.id.clone(),
            // The address stands in for a login: Google accounts have none. Unverified, the ID does.
            login: verified.first().cloned().unwrap_or_else(|| profile.id.clone()),
            name: profile.name.clone(),
            avatar_url: profile.avatar.clone(),
            verified_emails: verified,
            site: String::new(),
        },
    }
}
