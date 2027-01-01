//! Who a request acts for: a [`Principal`], a signed-in person or one of their personal tokens, with the access checks
//! every handler uses. Starting from VisualCI's (Apache-2.0, changed: project tokens and OAuth clients are gone).
//!
//! A handler takes `Principal` like any extractor. It's found, in order, from:
//! 1. the signed-in user (the session on web routes);
//! 2. a bearer token: a personal token (`flc_…`) acts as its user.
//!
//! Nobody found: `401`.

pub mod account_delete;
pub mod beta;
pub mod billing_owner;
pub mod device;
pub mod email_login;
pub mod forge_refusal;
pub mod identities;
pub mod invitation_admin;
pub mod invitations;
pub mod invitee;
pub mod me;
pub mod memberships;
pub mod org_delete;
pub mod orgs;
pub mod recent;
pub mod sign_in;
pub mod staff;
pub mod terms;
pub mod tokens;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use laravel::auth::Auth;
use laravel::db;

use crate::models::{User, UserToken, token_hash};

/// The prefix of a personal token, so one is recognisable in logs and secret scanners.
pub const TOKEN_PREFIX: &str = "flc_";

/// What someone may do in an organization, lowest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Sees the organization; changes nothing.
    Read,
    /// Uses what the organization has.
    Member,
    /// Also settings, tokens, billing and members. (The billing owner manages billing whatever their role:
    /// [`billing_owner`].)
    Admin,
}

impl Role {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Member => "member",
            Self::Admin => "admin",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "read" => Some(Self::Read),
            "member" => Some(Self::Member),
            "admin" => Some(Self::Admin),
            _ => None,
        }
    }
}

/// Who a request acts for.
#[derive(Clone, Debug)]
pub enum Principal {
    /// A person: signed in, or with a personal token.
    User { user: Box<User>, via: Via },
}

/// How a person's request reached us.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Via {
    /// The web app's session.
    Session,
    /// One of their personal tokens.
    Token { token_id: i64, name: String },
}

impl Principal {
    /// The person.
    #[must_use]
    pub fn user(&self) -> Option<&User> {
        match self {
            Self::User { user, .. } => Some(user),
        }
    }

    /// Their role in organization `org_id`, or `None` when they have none.
    ///
    /// # Errors
    /// On a database error.
    pub async fn role_in(&self, org_id: i64) -> laravel::Result<Option<Role>> {
        match self {
            Self::User { user, .. } => {
                let user_id = user.id;
                let role: Option<String> =
                    db::query!("SELECT role FROM memberships WHERE organization_id = {org_id} AND user_id = {user_id}")
                        .scalar()
                        .await?;
                Ok(role.as_deref().and_then(Role::parse))
            }
        }
    }

    /// Whether they have at least `role` in organization `org_id`.
    ///
    /// # Errors
    /// On a database error.
    pub async fn can(&self, role: Role, org_id: i64) -> laravel::Result<bool> {
        Ok(self.role_in(org_id).await?.is_some_and(|r| r >= role))
    }

    /// The principal a request's bearer token names, if it names one.
    ///
    /// # Errors
    /// On a database error.
    pub async fn from_token(token: &str) -> laravel::Result<Option<Self>> {
        if !token.starts_with(TOKEN_PREFIX) {
            return Ok(None);
        }
        let hash = token_hash(token);
        let Some(t) = UserToken::first_where(UserToken::token_hash.eq(&hash)).await? else { return Ok(None) };
        // When a token was last used, for the tokens page: written at most once a minute per token
        let id = t.id;
        db::query!(
            "UPDATE user_tokens SET last_used_at = now() WHERE id = {id} \
             AND (last_used_at IS NULL OR last_used_at < now() - interval '1 minute')"
        )
        .update()
        .await?;
        let Some(user) = User::find(t.user_id).await?.filter(|u| u.deleted_at.is_none()) else { return Ok(None) };
        Ok(Some(Self::User { user: Box::new(user), via: Via::Token { token_id: t.id, name: t.name } }))
    }
}

impl laravel::auth::Authorizable for Principal {}

impl<S: Send + Sync> FromRequestParts<S> for Principal {
    type Rejection = laravel::Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        // The session's user, or the OAuth token's behind Authenticate::via (a route without a session or guard has
        // no user here)
        if let Ok(auth) = <Auth<User> as FromRequestParts<S>>::from_request_parts(parts, state).await
            && let Some(user) = auth.user().await?
        {
            return Ok(Self::User { user: Box::new(user), via: Via::Session });
        }
        let bearer = parts
            .headers
            .get(axum::http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(str::trim);
        if let Some(token) = bearer
            && let Some(principal) = Self::from_token(token).await?
        {
            return Ok(principal);
        }
        Err(laravel::abort(401))
    }
}

/// `GET /api/v1/whoami`: who the request acts for, and how.
pub async fn whoami(principal: Principal) -> laravel::Result<axum::Json<serde_json::Value>> {
    let Principal::User { user, via } = &principal;
    let via = match via {
        Via::Session => serde_json::json!({ "source": "web" }),
        Via::Token { name, .. } => serde_json::json!({ "source": "token", "token_name": name }),
    };
    Ok(axum::Json(
        serde_json::json!({ "principal": { "kind": "user", "id": user.pid, "name": user.name }, "client": via }),
    ))
}

/// The sign-in routes, on the `web` group (they need the session).
pub fn routes(route: &mut laravel::prelude::Router) {
    route.get("/login", sign_in::login_page);
    crate::billing::routes::routes(route);
    tokens::routes(route);
    invitations::routes(route);
    orgs::routes(route);
    org_delete::routes(route);
    account_delete::routes(route);
    me::routes(route);
    terms::routes(route);
    device::routes(route);
    staff::routes(route);
    beta::routes(route);
    billing_owner::routes(route);
    memberships::routes(route);
    email_login::routes(route);
    crate::planes::routes(route);
    route.get("/auth/{forge}", sign_in::start);
    route.get("/auth/{forge}/callback", sign_in::callback);
    route.get("/auth/session", sign_in::session);
    route.get("/auth/providers", sign_in::providers);
    route.post("/auth/logout", sign_in::logout);
    // `/` is a route of its own: the static files would otherwise answer it with public/index.html before any route
    // runs. Signed out, it's the waitlist; signed in, the app.
    route.get("/", crate::waitlist::home);
    crate::waitlist::routes(route);
    // Anything else on the web group is a page of the React app
    route.fallback(crate::http::app_shell::app_shell);
}
