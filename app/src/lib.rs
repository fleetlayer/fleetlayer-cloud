//! Fleetlayer's hosted service on Laravel Rust: accounts, organizations, billing, email and the waitlist. Started from
//! VisualCI's server (Apache-2.0, see NOTICE).

pub mod auth;
pub mod billing;
pub mod cell_setup;
pub mod cells;
pub mod config;
pub mod console;
pub mod development;
pub mod domain;
pub mod events;
pub mod forge;
pub mod heartbeat;
pub mod http;
pub mod jobs;
pub mod listeners;
pub mod models;
pub mod notify;
pub mod plane_setup;
pub mod plane_staff;
pub mod planes;
pub mod reporting;
pub mod retention;
#[path = "../database/seeders/mod.rs"]
pub mod seeders;
pub mod support_staff;
pub mod support_windows;
pub mod testing;
pub mod waitlist;
pub mod waitlist_join;
pub mod waitlist_pages;

use laravel::Application;
use laravel::foundation::ApplicationBuilder;

laravel::db::migrations!(fn migrations = "database/migrations");

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_migrations(migrations())
        .with_auth(|auth, _| {
            auth.session::<models::Users>();
        })
        // Every setting, from the environment (config.rs)
        .with_config(config::install)
        .booted(async |app| {
            let config = app.config();
            let production = config.app.env.is_production();
            config::check(config)?;
            config::report(config);
            http::hosts::check(config.section::<config::HostUrls>(), production)?;
            forge::check_github(config)?;
            billing::check(config.section::<config::Stripe>(), &config.app.env)?;
            http::security::check(config, production)?;
            config.section::<config::DevLogin>().check(&config.app.env)?;
            config.section::<config::Postmark>().check(&config.app.env)?;
            config.section::<config::Terms>().check()?;
            config.section::<config::WaitlistOrigins>().check(production)?;
            Ok(())
        })
        // Errors to Sentry, when FLEETLAYER_SENTRY_DSN is set (reporting.rs)
        .with_logging(|logging, _| {
            if reporting::enabled() {
                logging.layer(reporting::tracing_layers());
            }
        })
        .with_middleware(|middleware, config| {
            let proxies = config.section::<config::Network>().trusted_proxies.clone();
            if let Err(e) = middleware.try_trust_proxies(proxies) {
                tracing::error!(error = %e, "FLEETLAYER_TRUSTED_PROXIES: trusting no proxies");
            }
            middleware.prepend(http::hosts::route_by_host);
            // The site's signed-in hint is read by its script: plain, not encrypted
            middleware.replace(laravel::cookie::EncryptCookies::except([auth::sign_in::SIGNED_IN_HINT]));
            // Laravel's TrustHosts would trust APP_URL's host alone, refusing the API host and the pods' own addresses
            // (probes). `route_by_host` is the host check instead: each configured host reaches only its own paths,
            // and in production any other host only `/up`.
            middleware.trust_hosts(["*"]);
            // The development sign-in (refused in production and unless FLEETLAYER_DEV_LOGIN is on) is posted by
            // scripts, which send no Sec-Fetch-Site and hold no CSRF token yet
            middleware.replace(laravel::http::middleware::PreventRequestForgery::new().except(["auth/dev-login"]));
            // Outermost, so every response gets the security headers, the host check's 404s included
            middleware.prepend(http::security::security_headers);
            // Outside even that, so everything a request reports carries its own trace (sc-13509)
            middleware.prepend(http::request_trace::request_trace);
        })
        .with_routing(|routing, config| {
            // The development sign-in exists only in local and testing, with FLEETLAYER_DEV_LOGIN on
            if config::DevLogin::routable(config) {
                routing.web(|route| {
                    route.post("/auth/dev-login", auth::sign_in::dev_login);
                });
            }
            routing
                .web(auth::routes)
                .api(http::api::routes)
                .routes(|route| {
                    route.post("/webhooks/stripe", billing::webhook::handle);
                    route.get("/status", http::status::status);
                    route.get("/.well-known/security.txt", http::security_txt::security_txt);
                    // fleetlayer.ai's form posts here from another site, so it's outside the `web` group: no session
                    // and no CSRF token, which that page can't hold. Double opt-in and the rate limits protect it.
                    waitlist_join::routes(route);
                })
                .health("/up");
        })
        .with_commands(|commands, _| {
            commands.add::<console::staff::UserCreate>();
            commands.add::<console::staff::BetaInvite>();
            commands.add::<console::staff::UserSetStaff>();
            commands.add::<console::staff::OrgAddMember>();
            commands.add::<console::staff::OrgSetPlan>();
            commands.add::<console::staff::OrgDelete>();
            commands.add::<console::billing_owner::OrgSetBillingOwner>();
            commands.add::<console::staff::StripeSetup>();
            commands.add::<console::staff::SentryTest>();
            commands.add::<console::staff::PlaneLapses>();
            commands.add::<console::staff::TrialNotices>();
        })
}
