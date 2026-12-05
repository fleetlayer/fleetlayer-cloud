//! The customer API's planes (sc-9504), with a personal token: list, ask for and show an organization's hosted control
//! planes, the same as the app's getting-started page (`crate::planes`). Deleting one is refused until the gate's
//! device chains exist: it will need a device's signature, never the login or a token alone (design §2).
//!
//! Only while `FLEETLAYER_ONBOARDING` is on; off, these are 404s.

use axum::response::{IntoResponse, Response};
use laravel::prelude::*;
use serde_json::{Value, json};

use super::{ApiError, Body};
use crate::auth::{Principal, Role};
use crate::config::Onboarding;
use crate::models::User;
use crate::planes::{self, REGIONS};

/// The signed-in person, or the 401 to answer with.
fn user(principal: Result<Principal, laravel::Error>) -> Result<User, ApiError> {
    match principal {
        Ok(Principal::User { user, .. }) => Ok(*user),
        Err(e) if e.status() == 401 => Err(ApiError::unauthorized("a personal access token is required")),
        // The token couldn't be checked (the database): an outage, not a refusal
        Err(e) => Err(ApiError::server(&e)),
    }
}

/// Organization `org`'s ID and the person's role there; a 404 when they aren't a member (or it doesn't exist).
async fn membership(user: &User, org: &str, onboarding: &Onboarding) -> Result<(i64, Role), ApiError> {
    if !onboarding.enabled {
        return Err(ApiError::not_found());
    }
    match crate::auth::invitations::org_role(user, org).await {
        Ok((org_id, _, role)) => Ok((org_id, role)),
        Err(e) if e.status() == 404 => Err(ApiError::not_found()),
        Err(e) => Err(ApiError::server(&e)),
    }
}

fn answer(r: Result<Value, ApiError>) -> Response {
    match r {
        Ok(v) => axum::Json(v).into_response(),
        Err(e) => e.into_response(),
    }
}

/// `GET /api/v1/orgs/{org}/planes`: `{planes: [...]}`, those that aren't deleted.
pub async fn list(
    principal: Result<Principal, laravel::Error>,
    onboarding: laravel::config::Section<Onboarding>,
    Params(org): Params<String>,
) -> Response {
    answer(
        async {
            let user = user(principal)?;
            let (org_id, _) = membership(&user, &org, &onboarding).await?;
            Ok(json!({ "planes": planes::planes_json(org_id, None).await? }))
        }
        .await,
    )
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatePlane {
    name: String,
    /// `eu`, the only region for now (the default).
    #[serde(default)]
    region: Option<String>,
}

/// `POST /api/v1/orgs/{org}/planes` (an admin): `{name, region?}` asks for the organization's plane; `{plane}`, its
/// state `requested`. 403 for a member who isn't an admin, 402 once the trial is over without a plan, 422 for a name or
/// region it refuses, 409 for a name that's taken or an organization that has its plane.
pub async fn create(
    principal: Result<Principal, laravel::Error>,
    onboarding: laravel::config::Section<Onboarding>,
    Params(org): Params<String>,
    Body(p): Body<CreatePlane>,
) -> Response {
    answer(
        async {
            let user = user(principal)?;
            let (org_id, role) = membership(&user, &org, &onboarding).await?;
            let region = p.region.unwrap_or_else(|| REGIONS[0].0.to_string());
            match planes::request_plane(&user, org_id, role, &p.name, &region).await? {
                Ok(plane) => Ok(json!({ "plane": plane })),
                Err(refused) => {
                    let kind = match refused {
                        planes::Refused::NotAdmin => "forbidden",
                        planes::Refused::Lapsed => "payment_required",
                        planes::Refused::Invalid(_) => "invalid",
                        planes::Refused::Conflict(_) => "conflict",
                    };
                    Err(ApiError::new(refused.status(), kind, refused.message()))
                }
            }
        }
        .await,
    )
}

/// `GET /api/v1/orgs/{org}/planes/{id}`: `{plane}`.
pub async fn show(
    principal: Result<Principal, laravel::Error>,
    onboarding: laravel::config::Section<Onboarding>,
    Params((org, id)): Params<(String, String)>,
) -> Response {
    answer(
        async {
            let user = user(principal)?;
            let (org_id, _) = membership(&user, &org, &onboarding).await?;
            let pid = laravel::str::Uuid::parse_str(&id).map_err(|_| ApiError::not_found())?.to_string();
            let plane =
                planes::planes_json(org_id, Some(&pid)).await?.into_iter().next().ok_or_else(ApiError::not_found)?;
            Ok(json!({ "plane": plane }))
        }
        .await,
    )
}

/// `DELETE /api/v1/orgs/{org}/planes/{id}`: refused (403 `device_signature_required`) until the gate's device chains
/// exist. A deleted plane can't be brought back, so neither a login nor a token is enough (design §2).
pub async fn delete(
    principal: Result<Principal, laravel::Error>,
    onboarding: laravel::config::Section<Onboarding>,
    Params((org, id)): Params<(String, String)>,
) -> Response {
    answer(
        async {
            let user = user(principal)?;
            let (org_id, _) = membership(&user, &org, &onboarding).await?;
            let pid = laravel::str::Uuid::parse_str(&id).map_err(|_| ApiError::not_found())?.to_string();
            if planes::planes_json(org_id, Some(&pid)).await?.is_empty() {
                return Err(ApiError::not_found());
            }
            Err(ApiError::new(
                403,
                "device_signature_required",
                "deleting a plane needs a signature from one of the organization's devices, which isn't available yet: \
             write to support to delete it",
            ))
        }
        .await,
    )
}
