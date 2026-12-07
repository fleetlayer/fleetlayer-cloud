//! Transactional emails (sc-8900, the emails side), ported from today's server. Each email is rendered from a
//! [`Kind`], recorded in the `emails` outbox under a `dedupe_key` that names the event and its period (so a threshold
//! emails once a month, an invoice once), and sent through Postmark by [`DeliverEmails`]: queued right after an email
//! is, and scheduled every five minutes for anything left over. A failed send stays pending and is retried; after five
//! attempts it's marked failed for staff to retry or dismiss. Billing emails go to an organization's billing email, or
//! else its billing owner, or else its admins; security emails go to the person concerned. People can turn off receipt-style
//! emails (plan changes); security emails and billing problems can't be.

pub mod outbox;
pub mod postmark;
pub mod render;
pub mod samples;

pub use outbox::{DeliverEmails, To, queue};
pub use render::{About, Kind, Preference, Rendered, render};

use laravel::event::{Event, listener};

use crate::auth::memberships::MembershipChanged;

/// Someone joined an organization or left it: tell them.
#[listener]
pub async fn membership_changed(event: Event<MembershipChanged>) -> laravel::Result<()> {
    let kind = match event.role {
        Some(role) => Kind::AddedToOrg { role: role.as_str().to_string() },
        None => Kind::RemovedFromOrg,
    };
    let key = format!("{}:{}:{}:{}", kind.name(), event.organization_id, event.user_id, event.changed_at);
    queue(&kind, To::User(event.user_id), Some(event.organization_id), &key).await?;
    Ok(())
}

/// How an email says a person can sign in here: the providers that are set up (`auth::sign_in::forges`), then the
/// link by email that always works. "Google, GitHub or a link by email"; "a link by email" when none is.
#[must_use]
pub fn sign_in_ways(forges: &[String]) -> String {
    let named: Vec<&str> = forges.iter().map(|f| if f == "github" { "GitHub" } else { "Google" }).collect();
    if named.is_empty() { "a link by email".to_string() } else { format!("{} or a link by email", named.join(", ")) }
}
