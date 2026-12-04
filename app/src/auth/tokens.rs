//! Personal tokens in the web app (`flc_…`, for the API and scripts). A token is shown once, when it's made; only its
//! SHA-256 and its first characters are kept. Making one emails a security notice. From VisualCI (Apache-2.0,
//! changed: project tokens are gone).

use laravel::auth::Authenticated;
use laravel::db;
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::models::{User, token_hash};
use crate::notify::{self, Kind, To};

pub fn routes(route: &mut Router) {
    route.get("/api/ui/me/tokens", list_user_tokens);
    route.post("/api/ui/me/tokens", create_user_token);
    route.delete("/api/ui/me/tokens/{id}", delete_user_token);
}

/// The security notice for a token just made, once per token. The token exists by now and is about to be shown, its
/// only showing: a notice that can't be queued is logged, never allowed to lose it.
async fn notice(kind: &Kind, user_id: i64, org_id: Option<i64>, key: &str) {
    if let Err(e) = notify::queue(kind, To::User(user_id), org_id, key).await {
        tracing::error!(user_id, key, error = %e, "a token's security notice wasn't queued");
    }
}

/// A new token: the prefix and 40 letters and digits. Returns it, its hash and what's shown of it.
pub(crate) fn generate(prefix: &str) -> (String, String, String) {
    let token = format!("{prefix}{}", laravel::str::random(40));
    let shown = token[..prefix.len() + 6].to_string();
    (token.clone(), token_hash(&token), shown)
}

#[laravel::input]
#[validate(authenticated)]
pub struct CreateToken {
    #[validate(required, max_length(100))]
    name: String,
}

/// The signed-in person's personal tokens.
pub async fn list_user_tokens(Authenticated(user): Authenticated<User>) -> laravel::Result<Json<Value>> {
    let user_id = user.id;
    let rows = db::query!(
        "SELECT id, name, token_prefix, to_char(last_used_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS last_used_at, \
         to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at \
         FROM user_tokens WHERE user_id = {user_id} ORDER BY id"
    )
    .select()
    .await?;
    let tokens: Vec<Value> = rows
        .iter()
        .map(|r| {
            Ok(json!({
                "id": r.try_get::<i64>("id")?,
                "name": r.try_get::<String>("name")?,
                "prefix": r.try_get::<String>("token_prefix")?,
                "last_used_at": r.try_get::<Option<String>>("last_used_at")?,
                "created_at": r.try_get::<String>("created_at")?,
            }))
        })
        .collect::<laravel::Result<_>>()?;
    Ok(Json(json!({ "tokens": tokens })))
}

/// A new personal token for `user_id`, named `name`, and its id. Only its hash is stored, so this is the one time
/// it's seen.
///
/// # Errors
/// On a database error.
pub async fn make_user_token(user_id: i64, name: &str) -> laravel::Result<(String, i64)> {
    let (token, hash, shown) = generate(super::TOKEN_PREFIX);
    let id: i64 = db::query!(
        "INSERT INTO user_tokens (user_id, name, token_hash, token_prefix, created_at, updated_at) \
         VALUES ({user_id}, {name}, {hash}, {shown}, now(), now()) RETURNING id"
    )
    .scalar()
    .await?
    .ok_or_else(|| laravel::Error::msg("no token id"))?;
    Ok((token, id))
}

/// Make a personal token. It's shown once.
pub async fn create_user_token(
    Authenticated(user): Authenticated<User>,
    Valid(p): Valid<CreateToken>,
) -> laravel::Result<Json<Value>> {
    let name = p.name.trim().to_string();
    if name.is_empty() {
        return Err(laravel::abort_with(422, "give the token a name"));
    }
    let user_id = user.id;
    let (token, id) = make_user_token(user_id, &name).await?;
    let kind = Kind::TokenCreated { name: name.clone() };
    notice(&kind, user_id, None, &format!("token_created:user:{id}")).await;
    Ok(Json(json!({ "token": token })))
}

/// Delete one of the signed-in person's tokens (anyone else's is left alone).
pub async fn delete_user_token(
    Authenticated(user): Authenticated<User>,
    Params(id): Params<i64>,
) -> laravel::Result<Json<Value>> {
    let user_id = user.id;
    db::query!("DELETE FROM user_tokens WHERE id = {id} AND user_id = {user_id}").delete().await?;
    Ok(Json(json!({ "ok": true })))
}
