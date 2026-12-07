//! Which account a Google or GitHub sign-in belongs to: the one its identity was linked to, else the one with an
//! address the provider vouched for (linked now, and its owner told; a staff account only for its first), else a new
//! one.

use laravel::db;

use crate::forge::Identity;
use crate::models::User;

/// The user who owns this forge identity, if anyone.
async fn identity_owner(id: &Identity) -> laravel::Result<Option<i64>> {
    let (forge, site, forge_id) = (id.forge.as_str(), id.site.as_str(), id.id.as_str());
    db::query!("SELECT user_id FROM identities WHERE forge = {forge} AND site = {site} AND forge_user_id = {forge_id}")
        .scalar::<i64>()
        .await
}

async fn user_by_email(id: &Identity) -> laravel::Result<Option<User>> {
    for address in id.trusted_emails() {
        if let Some(user) = User::query().filter(db::raw!("lower(email) = {address}")).first().await? {
            return Ok(Some(user));
        }
    }
    Ok(None)
}

/// Whether this sign-in would make a new account.
pub(super) async fn is_new_person(id: &Identity) -> laravel::Result<bool> {
    Ok(identity_owner(id).await?.is_none() && user_by_email(id).await?.is_none())
}

/// The user a sign-in belongs to, and whether it was made just now.
pub(super) async fn user_for_sign_in(id: &Identity) -> laravel::Result<(User, bool)> {
    if let Some(owner) = identity_owner(id).await? {
        let user = User::find(owner).await?.ok_or_else(|| laravel::abort(404))?;
        let (login, forge, site, forge_id) = (id.login.as_str(), id.forge.as_str(), id.site.as_str(), id.id.as_str());
        db::query!(
            "UPDATE identities SET login = {login}, updated_at = now() \
             WHERE forge = {forge} AND site = {site} AND forge_user_id = {forge_id}"
        )
        .update()
        .await?;
        return Ok((user, false));
    }
    let (user, created) = match user_by_email(id).await? {
        // A staff account links its first sign-in by address (made with `user:create`, it has none), and after that
        // only ever signs in the ways it already has (sc-10760)
        Some(u) if u.staff && has_identity(u.id).await? => {
            return Err(laravel::abort_with(
                403,
                "this address belongs to a staff account, which signs in only the ways it already has",
            ));
        }
        Some(u) => (u, false),
        None => (super::sign_in::new_user(id).await?, true),
    };
    let (user_id, forge, site, forge_id, login) =
        (user.id, id.forge.as_str(), id.site.as_str(), id.id.as_str(), id.login.as_str());
    db::query!(
        "INSERT INTO identities (user_id, forge, site, forge_user_id, login, created_at, updated_at) \
         VALUES ({user_id}, {forge}, {site}, {forge_id}, {login}, now(), now())"
    )
    .insert()
    .await?;
    if !created {
        // Linked to an account by its address: its owner hears, in case it wasn't them (sc-10760)
        let kind =
            crate::notify::Kind::IdentityLinked { provider: id.forge.label().to_string(), login: id.login.clone() };
        let key = format!("identity_linked:{user_id}:{forge}:{site}:{forge_id}");
        crate::notify::queue(&kind, crate::notify::To::User(user_id), None, &key).await?;
    }
    Ok((user, created))
}

async fn has_identity(user_id: i64) -> laravel::Result<bool> {
    let found: Option<i64> = db::query!("SELECT id FROM identities WHERE user_id = {user_id} LIMIT 1").scalar().await?;
    Ok(found.is_some())
}
