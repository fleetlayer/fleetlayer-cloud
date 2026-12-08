//! The REST API, under `/api` (`/api/v1/...`), for scripts and agents with a personal token. Errors are
//! `{"error": <kind>, "description": <message>}`, and an unreadable body is a 422 `{"error": "invalid body: …"}`. From
//! VisualCI (Apache-2.0, changed: the builds API is gone).

pub mod planes;
pub mod support;

use axum::http::StatusCode;
use laravel::prelude::*;
use serde_json::json;

pub fn routes(route: &mut Router) {
    route.get("/v1/version", async || {
        Json(json!({ "fleetlayer_cloud": env!("CARGO_PKG_VERSION"), "laravel": laravel::VERSION }))
    });
    route.get("/v1/whoami", crate::auth::whoami);
    route.post("/v1/support/feedback", support::feedback);
    route.get("/v1/orgs/{org}/planes", planes::list);
    route.post("/v1/orgs/{org}/planes", planes::create);
    route.get("/v1/orgs/{org}/planes/{id}", planes::show);
    route.delete("/v1/orgs/{org}/planes/{id}", planes::delete);
    route.get("/v1/planes/by-setup-code/{hash}", crate::plane_setup::by_setup_code);
    crate::auth::device::api_routes(route);
    route.fallback(async || laravel::abort(404));
}

/// An API error, in today's JSON.
#[derive(Debug)]
pub struct ApiError {
    status: StatusCode,
    body: serde_json::Value,
}

impl ApiError {
    /// Any status, with an error kind and a message.
    #[must_use]
    pub fn new(status: u16, error: &str, message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            body: json!({ "error": error, "description": message.into() }),
        }
    }

    #[must_use]
    pub fn bad_request(message: impl Into<String>) -> Self {
        Self { status: StatusCode::BAD_REQUEST, body: json!({ "error": "Bad Request", "description": message.into() }) }
    }

    #[must_use]
    pub fn conflict(message: impl Into<String>) -> Self {
        Self { status: StatusCode::CONFLICT, body: json!({ "error": "conflict", "description": message.into() }) }
    }

    #[must_use]
    pub fn too_many_requests(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::TOO_MANY_REQUESTS,
            body: json!({ "error": "too_many_requests", "description": message.into() }),
        }
    }

    #[must_use]
    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            body: json!({ "error": "unauthorized", "description": message.into() }),
        }
    }

    #[must_use]
    pub fn not_found() -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            body: json!({ "error": "not_found", "description": "Resource was not found" }),
        }
    }

    #[must_use]
    pub fn unreadable(e: &serde_json::Error) -> Self {
        Self { status: StatusCode::UNPROCESSABLE_ENTITY, body: json!({ "error": format!("invalid body: {e}") }) }
    }

    #[must_use]
    pub fn server(e: &laravel::Error) -> Self {
        if super::busy(e) {
            tracing::warn!("API request: every database connection is busy");
            return Self {
                status: StatusCode::SERVICE_UNAVAILABLE,
                body: json!({ "error": "busy", "description": "Fleetlayer is busy right now: retry in a few seconds." }),
            };
        }
        tracing::error!(error = %e, "API request failed");
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            body: json!({ "error": "internal_server_error", "description": "Internal Server Error" }),
        }
    }
}

impl From<laravel::Error> for ApiError {
    fn from(e: laravel::Error) -> Self {
        Self::server(&e)
    }
}

impl axum::response::IntoResponse for ApiError {
    fn into_response(self) -> axum::response::Response {
        let mut response = axum::response::IntoResponse::into_response((self.status, axum::Json(self.body)));
        if self.status == StatusCode::SERVICE_UNAVAILABLE {
            response.headers_mut().insert(axum::http::header::RETRY_AFTER, super::RETRY_AFTER_SECONDS.into());
        }
        response
    }
}

/// A JSON body, read strictly: a field the endpoint doesn't take, a missing one or a wrong type is a 422 that says
/// which, never ignored. The request structs deny unknown fields.
pub struct Body<T>(pub T);

impl<T: serde::de::DeserializeOwned, S: Send + Sync> axum::extract::FromRequest<S> for Body<T> {
    type Rejection = axum::response::Response;

    async fn from_request(request: axum::extract::Request, state: &S) -> Result<Self, Self::Rejection> {
        use axum::response::IntoResponse as _;
        let bytes = axum::body::Bytes::from_request(request, state).await.map_err(|e| e.into_response())?;
        serde_json::from_slice(&bytes).map(Body).map_err(|e| ApiError::unreadable(&e).into_response())
    }
}
