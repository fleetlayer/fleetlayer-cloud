//! A sign-in the forge sent back without an account (sc-13418). Laravel Rust's social login turns a callback's
//! `error=` parameter, and a code the forge won't exchange, into a `502` whose message quotes the parameter or the
//! forge's answer. A `5xx` is logged at `ERROR`, so Sentry got an issue for each, titled with whatever text the visitor
//! put in the URL: on 24 Dec 2026 a probe opened four, one titled `<script>alert(1)</script>`. Anyone can visit the
//! callback with any `error`, and anyone can send a made-up code. Both are the visitor's outcome, not a server fault:
//! they're logged as a warning with no text from the request, and the visitor gets the sign-in page again (a `400`) saying it didn't finish.
//!
//! A forge refusing the exchange for another reason (this app's client secret wrong, the forge down) is still a server
//! fault and still reported.

use laravel::auth::social;

/// What the sign-in page (a 400) says when the forge sent them back without an account.
pub const SIGN_IN_DIDNT_FINISH: &str = "The sign-in didn't finish. Please try again.";

/// OAuth's error codes a callback can carry (RFC 6749, section 4.1.2.1), the only ones a warning names.
const CALLBACK_CODES: &[&str] = &[
    "invalid_request",
    "unauthorized_client",
    "unsupported_response_type",
    "invalid_scope",
    "server_error",
    "temporarily_unavailable",
    "application_suspended",
    "redirect_uri_mismatch",
];

/// Token-exchange answers that mean the code itself was no good: made up, used already or expired.
const BAD_CODE: &[&str] = &["bad_verification_code", "invalid_grant"];

/// What went wrong, when it was the visitor's outcome.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The callback carried `error=`: one of OAuth's codes, or `None` for anything else.
    Callback(Option<&'static str>),
    /// The forge wouldn't exchange the code.
    BadCode,
}

/// The first `` `…` `` in a message.
fn quoted(message: &str) -> Option<&str> {
    let (_, rest) = message.split_once('`')?;
    rest.split_once('`').map(|(q, _)| q)
}

/// Whether `e` is a visitor's outcome, and which.
pub fn of(e: &social::Error) -> Option<Refusal> {
    let social::Error::Provider(message) = e else { return None };
    let code = quoted(message)?;
    if message.contains("` to the callback") {
        return Some(Refusal::Callback(CALLBACK_CODES.iter().copied().find(|c| *c == code)));
    }
    (message.contains("refused the token exchange") && BAD_CODE.contains(&code)).then_some(Refusal::BadCode)
}

/// Log it, with nothing from the request but a known code.
pub fn warn(forge: &str, r: &Refusal) {
    match r {
        Refusal::Callback(code) => {
            tracing::warn!(forge, code = code.unwrap_or("other"), "a sign-in came back from the forge with an error")
        }
        Refusal::BadCode => {
            tracing::warn!(forge, "a sign-in's code was refused by the forge (made up, used or expired)")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(m: &str) -> social::Error {
        social::Error::Provider(m.to_string())
    }

    #[test]
    fn the_probes_are_the_visitors_outcome_and_real_faults_are_not() {
        // The Sentry issues of 24 and 25 Dec (FLEETLAYER-CLOUD-SERVER-3 to -7).
        let e = provider("GitHub returned `bad_thing` to the callback: <script>alert(1)</script>");
        assert_eq!(of(&e), Some(Refusal::Callback(None)));
        assert_eq!(of(&provider("GitHub returned `foo` to the callback")), Some(Refusal::Callback(None)));
        let e = provider("GitHub returned `server_error` to the callback");
        assert_eq!(of(&e), Some(Refusal::Callback(Some("server_error"))));
        let e = provider("GitHub refused the token exchange with HTTP 200 and `bad_verification_code`: The code …");
        assert_eq!(of(&e), Some(Refusal::BadCode));
        assert_eq!(
            of(&provider("Google refused the token exchange with HTTP 400 and `invalid_grant`")),
            Some(Refusal::BadCode)
        );
        // This app's own misconfiguration, or the forge failing: still reported.
        assert_eq!(
            of(&provider("GitHub refused the token exchange with HTTP 200 and `incorrect_client_credentials`")),
            None
        );
        assert_eq!(of(&provider("GitHub refused the token exchange with HTTP 503: unavailable")), None);
        assert_eq!(of(&social::Error::InvalidState), None);
    }
}
