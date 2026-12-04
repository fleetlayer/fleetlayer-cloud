//! The React app: Laravel serves the built frontend's files from `public/` as they are, and any other page
//! path gets the app's `index.html`, so client-side routes such as `/acme/billing` load. A path that names a file
//! (`/favicon.ico`, `/logo.png`) and isn't there gets a 404 instead of the page: crawlers would take the HTML for the
//! file, and Cloudflare caches by extension for hours. So does anything under `/api/`, and anything but GET or HEAD.

use axum::http::{Method, Uri};

use super::hosts::Host;
use crate::config::HostUrls;

/// Whether the path's last segment names a file (`logo.png`), other than an HTML page.
#[must_use]
pub fn names_a_file(path: &str) -> bool {
    path.rsplit('/')
        .next()
        .and_then(|last| last.rsplit_once('.'))
        .is_some_and(|(stem, ext)| !stem.is_empty() && !ext.is_empty() && !ext.eq_ignore_ascii_case("html"))
}

/// The web group's fallback. Only the app host serves the app's pages (or every host, when the hosts aren't
/// configured): another host's unknown paths, such as an API path that doesn't exist, are a 404, never the app.
pub async fn app_shell(
    method: Method,
    uri: Uri,
    headers: axum::http::HeaderMap,
    hosts: laravel::config::Section<HostUrls>,
    _auth: laravel::auth::Auth<crate::models::User>,
) -> laravel::Result<laravel::http::Response> {
    let path = uri.path();
    if !(method == Method::GET || method == Method::HEAD) || names_a_file(path) || path.starts_with("/api/") {
        return Err(laravel::abort(404));
    }
    let configured = [&hosts.site, &hosts.app, &hosts.api].iter().all(|u| u.is_some());
    let host = headers.get(axum::http::header::HOST).and_then(|h| h.to_str().ok()).unwrap_or_default();
    let host = host.rsplit_once(':').filter(|(_, p)| p.bytes().all(|b| b.is_ascii_digit())).map_or(host, |(h, _)| h);
    if configured && hosts.classify(&host.to_ascii_lowercase()) != Some(Host::App) {
        return Err(laravel::abort(404));
    }
    // The page the security policy was built from at boot; read now only when there was none then (a dev server)
    let html = match super::security::index_html() {
        Some(html) => html.to_string(),
        None => tokio::fs::read_to_string(laravel::config().app.public_path("index.html"))
            .await
            .map_err(|_| laravel::abort(404))?,
    };
    let html = if configured { with_hosts(&html, &hosts) } else { html };
    Ok(laravel::http::Response::new(laravel::view::Html::raw(html)).with_header("cache-control", "no-cache"))
}

/// The page with the three hosts as meta tags after its `<meta charset>`, which the frontend reads
/// (frontend/src/lib/hosts.ts). Meta
/// tags change none of the script hashes the security policy was built from.
#[must_use]
pub fn with_hosts(html: &str, hosts: &HostUrls) -> String {
    let attribute = |v: &str| v.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;");
    let tags: String = [("site", &hosts.site), ("app", &hosts.app), ("api", &hosts.api)]
        .into_iter()
        .map(|(name, url)| {
            let url = url.as_deref().unwrap_or_default().trim().trim_end_matches('/');
            format!("<meta name=\"fleetlayer-{name}-url\" content=\"{}\" />", attribute(url))
        })
        .collect();
    let lower = html.to_ascii_lowercase();
    match lower.find("<meta charset").and_then(|at| html[at..].find('>').map(|end| at + end + 1)) {
        Some(after) => format!("{}{tags}{}", &html[..after], &html[after..]),
        None => html.replacen("<head>", &format!("<head>{tags}"), 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_carries_the_hosts_after_its_charset() {
        let hosts = HostUrls {
            site: Some("https://fleetlayer.test".into()),
            app: Some("https://app.fleetlayer.test/".into()),
            api: Some("https://api.fleetlayer.test\"><script>".into()),
        };
        let page = with_hosts("<!doctype html><html><head><meta charset=\"UTF-8\" /><title>x</title>", &hosts);
        assert!(page.starts_with(
            "<!doctype html><html><head><meta charset=\"UTF-8\" /><meta name=\"fleetlayer-site-url\" \
             content=\"https://fleetlayer.test\" /><meta name=\"fleetlayer-app-url\" content=\"https://app.fleetlayer.test\" />"
        ));
        assert!(page.contains("content=\"https://api.fleetlayer.test&quot;&gt;&lt;script&gt;\""), "{page}");
        assert!(page.ends_with("<title>x</title>"));
    }

    #[test]
    fn file_paths_are_told_apart_from_pages() {
        for page in ["/", "/acme/billing", "/account", "/docs.html", "/a.b/c"] {
            assert!(!names_a_file(page), "{page}");
        }
        for file in ["/favicon.ico", "/logo.png", "/assets/app-1234.js", "/robots.txt"] {
            assert!(names_a_file(file), "{file}");
        }
    }
}
