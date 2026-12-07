//! `GET /.well-known/security.txt` (RFC 9116) on the app host: who to tell about a vulnerability. The same text as
//! fleetlayer.ai's (fleetlayer/fleetlayer, `site/public/.well-known/security.txt`) but for its Canonical line.
//!
//! Readers ignore it after its Expires date. `/status` gives the days left (`security_txt_days_left`), and
//! `scripts/ci/check-security-txt` fails 60 days before: set a new date under a year ahead, the same as the site's.

use laravel::time::Timestamp;

/// The file as served.
pub const TEXT: &str = include_str!("security.txt");

pub async fn security_txt() -> laravel::http::Response {
    laravel::http::Response::new(TEXT)
        .with_header("content-type", "text/plain; charset=utf-8")
        .with_header("cache-control", "public, max-age=86400")
}

/// Whole days from `now` until the file's Expires date (negative once it's past); None when it has none.
#[must_use]
pub fn days_left(now: Timestamp) -> Option<i64> {
    let expires: Timestamp = TEXT.lines().find_map(|l| l.strip_prefix("Expires:"))?.trim().parse().ok()?;
    Some((expires.as_second() - now.as_second()).div_euclid(86_400))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_names_the_app_and_has_a_date_to_expire() {
        assert!(TEXT.lines().any(|l| l == "Canonical: https://app.fleetlayer.ai/.well-known/security.txt"));
        assert!(TEXT.lines().any(|l| l == "Contact: mailto:security@fleetlayer.ai"));
        let at: Timestamp = "2027-11-30T23:00:00Z".parse().expect("timestamp");
        assert_eq!(days_left(at), Some(0));
        let at: Timestamp = "2027-12-02T00:00:00Z".parse().expect("timestamp");
        assert_eq!(days_left(at), Some(-1));
    }
}
