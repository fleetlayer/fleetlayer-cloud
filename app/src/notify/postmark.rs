//! Sending one email through Postmark's API (`FLEETLAYER_POSTMARK_SERVER_TOKEN`, `FLEETLAYER_MAIL_FROM`,
//! `FLEETLAYER_MAIL_REPLY_TO`). Without a token, nothing is sent and the outbox keeps the emails pending.
//!
//! The end-to-end tests point it at a stand-in (`FLEETLAYER_POSTMARK_API_URL`, e2e/fakes), in development only:
//! [`Postmark::check`] stops the app booting anywhere else with it set, and [`Postmark::api`] ignores it there.

use laravel::config::app::Environment;
use laravel::http::client;
use serde_json::json;

use crate::config::Postmark;

/// Postmark's API.
pub const API: &str = "https://api.postmarkapp.com";

impl Postmark {
    /// Where emails are posted: Postmark's API, or in development the stand-in `FLEETLAYER_POSTMARK_API_URL` names.
    #[must_use]
    pub fn api(&self, env: &Environment) -> &str {
        match self.api_url.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
            Some(url) if crate::development::development(env) => url.trim_end_matches('/'),
            _ => API,
        }
    }

    /// Anything but development refuses to boot with `FLEETLAYER_POSTMARK_API_URL` set: every email, sign-in links
    /// included, would go to that address instead of Postmark.
    ///
    /// # Errors
    /// That.
    pub fn check(&self, env: &Environment) -> laravel::Result<()> {
        crate::development::development_only(
            "FLEETLAYER_POSTMARK_API_URL",
            self.api_url.as_deref(),
            env,
            "every email, sign-in links included, would go there instead of Postmark",
        )
    }
}

/// Postmark's `ErrorCode` for a recipient it has marked inactive: a hard bounce, a spam complaint or a manual
/// suppression. It refuses every email to that address until the mark is lifted, so trying again can't help.
pub const INACTIVE_RECIPIENT: i64 = 406;

/// Why an email wasn't sent.
#[derive(Debug)]
pub enum Refused {
    /// Postmark has marked the recipient inactive (HTTP 422, `ErrorCode` 406): no retry can deliver it.
    InactiveRecipient(String),
    /// Anything else: Postmark unreachable, or refusing for another reason. Worth trying again.
    Other(laravel::Error),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InactiveRecipient(message) => {
                write!(f, "Postmark: inactive recipient (ErrorCode {INACTIVE_RECIPIENT}): {message}")
            }
            Self::Other(e) => write!(f, "{e}"),
        }
    }
}

/// Send one email with its text and HTML bodies.
///
/// # Errors
/// When Postmark can't be reached or refuses the message, saying whether it refused because the recipient is
/// inactive.
pub async fn send(
    config: &Postmark,
    token: &str,
    to: &str,
    subject: &str,
    text: &str,
    html: &str,
    reply_to: Option<&str>,
) -> Result<(), Refused> {
    let body = json!({
        "From": config.from,
        "To": to,
        "ReplyTo": reply_to.unwrap_or(&config.reply_to),
        "Subject": subject,
        "TextBody": text,
        "HtmlBody": html,
        "MessageStream": "outbound",
    });
    let api = config.api(&laravel::config().app.env);
    let response = client::post(format!("{api}/email"))
        .header("X-Postmark-Server-Token", token)
        .accept_json()
        .timeout(std::time::Duration::from_secs(10))
        .json(&body)
        .await
        .map_err(|e| Refused::Other(e.into()))?;
    if !response.successful() {
        let detail: serde_json::Value = response.json().unwrap_or_default();
        if response.status() == 422 && detail["ErrorCode"].as_i64() == Some(INACTIVE_RECIPIENT) {
            return Err(Refused::InactiveRecipient(detail["Message"].as_str().unwrap_or_default().to_string()));
        }
        let (status, code, message) = (response.status(), &detail["ErrorCode"], &detail["Message"]);
        return Err(Refused::Other(laravel::Error::msg(format!(
            "Postmark: HTTP {status}: ErrorCode {code}: {message}"
        ))));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn postmark(api_url: Option<&str>) -> Postmark {
        Postmark {
            token: Some("t".into()),
            from: "Fleetlayer <test@example.com>".into(),
            reply_to: "test@example.com".into(),
            api_url: api_url.map(str::to_string),
        }
    }

    /// The stand-in is used only in development: anywhere else emails go to Postmark whatever the setting says.
    #[test]
    fn the_stand_in_is_used_only_in_development() {
        let stand_in = postmark(Some(" http://127.0.0.1:5161/postmark/ "));
        assert_eq!(stand_in.api(&Environment::Local), "http://127.0.0.1:5161/postmark");
        assert_eq!(stand_in.api(&Environment::Testing), "http://127.0.0.1:5161/postmark");
        assert_eq!(stand_in.api(&Environment::Production), API);
        assert_eq!(stand_in.api(&Environment::Staging), API);
        assert_eq!(stand_in.api(&Environment::Other("preview".into())), API);
        assert!(stand_in.check(&Environment::Local).is_ok());
        assert!(stand_in.check(&Environment::Production).is_err());
        for unset in [None, Some(""), Some("  ")] {
            assert_eq!(postmark(unset).api(&Environment::Local), API);
            assert!(postmark(unset).check(&Environment::Production).is_ok());
        }
    }
}
