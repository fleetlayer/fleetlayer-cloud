//! Routing by hostname. One server answers for the app and API hosts, and each serves only its own paths. From
//! VisualCI (Apache-2.0, changed: no MCP host).
//!
//! - the app (`app.fleetlayer.ai`): the waitlist, the React app, sign-in and the app's own `/api/ui` calls.
//! - the API (`api.fleetlayer.ai`): `/api/v1` for the CLI and clients, the webhooks and `/status`.
//!
//! The site (`fleetlayer.ai`) is static and hosted elsewhere; a request for it that reaches the server anyway gets a
//! 404, and so does any path a host doesn't serve. `/up` answers on every host.
//!
//! In production, a request for any other host (a pod's own address for probes) reaches only `/up`. Elsewhere (a dev
//! server) it gets every path, and so does everything when the hosts aren't configured.

use laravel::config::Section;
use laravel::http::{Next, Request, Response, middleware};

use crate::config::HostUrls;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Host {
    Site,
    App,
    Api,
}

/// A URL's host name, lowercased.
fn name_of(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split('/').next()?;
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = host.rsplit_once(':').filter(|(_, p)| p.chars().all(|c| c.is_ascii_digit())).map_or(host, |(h, _)| h);
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

impl HostUrls {
    /// Which of the three hosts a request's host name is, when they're all configured.
    #[must_use]
    pub fn classify(&self, name: &str) -> Option<Host> {
        let all = [(Host::Site, &self.site), (Host::App, &self.app), (Host::Api, &self.api)];
        if all.iter().any(|(_, url)| url.is_none()) {
            return None;
        }
        all.into_iter()
            .find(|(_, url)| url.as_deref().and_then(name_of).is_some_and(|n| n == name))
            .map(|(host, _)| host)
    }

    pub fn site(&self) -> &str {
        self.site.as_deref().unwrap_or("").trim_end_matches('/')
    }

    /// The web app's address for links in emails and redirects: `FLEETLAYER_APP_URL`, else `http://localhost`.
    #[must_use]
    pub fn app_url(&self) -> &str {
        self.app.as_deref().filter(|u| !u.trim().is_empty()).unwrap_or("http://localhost").trim_end_matches('/')
    }
}

fn under(path: &str, prefix: &str) -> bool {
    path == prefix || path.strip_prefix(prefix).is_some_and(|rest| rest.starts_with('/'))
}

fn is_site_path(path: &str) -> bool {
    under(path, "/docs") || matches!(path, "/llms.txt" | "/llms-full.txt" | "/install.sh")
}

/// Whether `host` serves `path`.
#[must_use]
pub fn serves(host: Host, path: &str) -> bool {
    let health = path == "/up";
    match host {
        Host::Site => false,
        Host::Api => health || under(path, "/api/v1") || under(path, "/webhooks") || path == "/status",
        // The app's client-side routes (`/account`, `/<org>/...`) can be any path, so the app serves everything that
        // isn't another host's.
        Host::App => {
            path == "/"
                || !(is_site_path(path)
                    || under(path, "/api/v1")
                    || under(path, "/webhooks")
                    || under(path, "/internal")
                    || path == "/status")
        }
    }
}

/// The path the host check judges: percent-decoded, repeated slashes collapsed and lowercased, so `/%61pi/v1`,
/// `//api/v1` and `/API/v1` are all `/api/v1` and can't reach another host's routes through a lenient router.
#[must_use]
pub fn normalized(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(byte) = u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("zz"), 16)
        {
            decoded.push(byte);
            i += 3;
        } else {
            decoded.push(bytes[i]);
            i += 1;
        }
    }
    let text = String::from_utf8_lossy(&decoded).to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if !(c == '/' && out.ends_with('/')) {
            out.push(c);
        }
    }
    if out.is_empty() { "/".to_string() } else { out }
}

/// In production, either none of the three host URLs is set (one host serves everything, whose URLs all come from
/// `APP_URL`) or all three are, each with a host name and no two the same. Setting only some would
/// leave the others' paths on every host, and a URL without a host, or a repeated one, would route nothing to it.
/// Called at boot.
///
/// # Errors
/// In production, when only some are set, or one has no host name (`app.fleetlayer.ai` without `https://`) or repeats
/// another.
pub fn check(hosts: &HostUrls, production: bool) -> laravel::Result<()> {
    let set = |u: &Option<String>| u.as_deref().is_some_and(|u| !u.trim().is_empty());
    if !production || ![&hosts.site, &hosts.app, &hosts.api].into_iter().any(set) {
        return Ok(());
    }
    let urls =
        [("FLEETLAYER_SITE_URL", &hosts.site), ("FLEETLAYER_APP_URL", &hosts.app), ("FLEETLAYER_API_URL", &hosts.api)];
    let mut problems = Vec::new();
    let mut seen: Vec<(String, &str)> = Vec::new();
    for (name, url) in urls {
        match url.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
            None => problems.push(format!("{name} isn't set (set all three host URLs, or none for one host)")),
            Some(url) => match name_of(url) {
                None => problems.push(format!("{name} has no host name ({url:?}: it needs https://)")),
                Some(host) => match seen.iter().find(|(h, _)| *h == host) {
                    Some((_, other)) => problems.push(format!("{name} has the same host as {other} ({host})")),
                    None => seen.push((host, name)),
                },
            },
        }
    }
    if problems.is_empty() {
        return Ok(());
    }
    Err(laravel::Error::msg(format!("routing by hostname in production: {}", problems.join("; "))))
}

/// Whether every host's URL is set.
fn configured(hosts: &HostUrls) -> bool {
    [&hosts.site, &hosts.app, &hosts.api].iter().all(|u| u.as_deref().is_some_and(|u| !u.trim().is_empty()))
}

/// What a request for any other host may reach in production: the health check (probes on a pod's own address).
/// Anything else is a 404, so a host header nobody configured can't reach the app's or the API's routes.
#[must_use]
pub fn unknown_host_serves(path: &str) -> bool {
    path == "/up"
}

/// Global middleware: each host serves only its own paths.
#[middleware]
pub async fn route_by_host(hosts: Section<HostUrls>, request: Request, next: Next) -> Response {
    let path = normalized(request.path());
    let Some(here) = hosts.classify(&request.host().to_ascii_lowercase()) else {
        if configured(&hosts) && laravel::config().app.env.is_production() && !unknown_host_serves(&path) {
            return not_found(&hosts);
        }
        return next.run(request).await;
    };
    if !serves(here, &path) {
        return not_found(&hosts);
    }
    next.run(request).await
}

fn not_found(hosts: &HostUrls) -> Response {
    let site = hosts.site();
    let page = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>Not found · Fleetlayer</title>\
         <p>There's nothing here. See <a href=\"{site}/\">Fleetlayer</a> or <a href=\"{site}/docs/\">the docs</a>.</p>\n"
    );
    Response::new(laravel::view::Html::raw(page)).with_status(404).with_header("cache-control", "no-store")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_host_serves_only_its_own_paths() {
        for path in ["/", "/docs/", "/llms.txt", "/account", "/api/v1/whoami", "/status"] {
            assert!(!serves(Host::Site, path), "site {path}");
        }
        for path in
            ["/", "/account", "/acme/billing", "/auth/github/callback", "/api/ui/me", "/assets/x.js", "/waitlist"]
        {
            assert!(serves(Host::App, path), "app {path}");
        }
        for path in ["/docs/", "/llms.txt", "/install.sh", "/api/v1/whoami", "/webhooks/stripe", "/status"] {
            assert!(!serves(Host::App, path), "app {path}");
        }
        for path in ["/api/v1/whoami", "/webhooks/stripe", "/status", "/up"] {
            assert!(serves(Host::Api, path), "api {path}");
        }
        for path in ["/", "/api/ui/me", "/favicon.ico", "/waitlist"] {
            assert!(!serves(Host::Api, path), "api {path}");
        }
    }

    #[test]
    fn odd_paths_are_judged_as_what_they_reach() {
        for odd in ["/%61pi/v1/whoami", "//api/v1/whoami", "/API/v1", "/api//v1/x", "/%2Fapi/v1"] {
            let path = normalized(odd);
            assert!(!serves(Host::App, &path), "{odd} ({path}) on the app host");
            assert!(serves(Host::Api, &path), "{odd} ({path}) on the API host");
        }
        assert_eq!(normalized(""), "/");
        assert_eq!(normalized("/a%zz"), "/a%zz", "an invalid escape stays as it is");
    }

    #[test]
    fn production_needs_all_three_urls() {
        let urls = |app: Option<&str>| HostUrls {
            site: Some("https://fleetlayer.ai".into()),
            app: app.map(str::to_string),
            api: Some("https://api.fleetlayer.ai".into()),
        };
        assert!(check(&urls(None), true).is_err(), "only some of them");
        assert!(check(&urls(None), false).is_ok(), "development serves every path");
        let none = HostUrls { site: None, app: None, api: None };
        assert!(check(&none, true).is_ok(), "one host serves everything");
        assert!(check(&urls(Some("https://app.fleetlayer.ai")), true).is_ok());
        // A bare host name, or the same host twice, would route nothing to it
        assert!(check(&urls(Some("app.fleetlayer.ai")), true).is_err());
        assert!(check(&urls(Some("https://api.fleetlayer.ai")), true).is_err());
    }

    #[test]
    fn host_names_come_from_the_urls() {
        assert_eq!(name_of("https://App.Fleetlayer.ai/").as_deref(), Some("app.fleetlayer.ai"));
        assert_eq!(name_of("http://docspring-dev.hs:5250").as_deref(), Some("docspring-dev.hs"));
        assert_eq!(name_of("not a url"), None);
    }
}
