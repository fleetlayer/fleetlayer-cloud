//! Listeners for the domain's and the auth side's events.

use laravel::event::{Event, listener};

use crate::auth::sign_in::SignedUp;
use crate::models::{Organization, User};

/// A new account gets its own organization.
#[listener]
pub async fn give_new_users_an_organization(event: Event<SignedUp>) -> laravel::Result<()> {
    let user = User::find_or_fail(event.user_id).await?;
    Organization::create_personal(&user).await?;
    Ok(())
}
