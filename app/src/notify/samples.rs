//! Every email with sample data, for staff's preview page (/staff/emails) and the snapshot tests.

use super::Kind;

/// Every template with sample data, for the staff preview page and the snapshot tests.
#[must_use]
pub fn samples() -> Vec<(&'static str, Kind)> {
    vec![
        ("Subscription ended", Kind::SubscriptionEnded),
        ("Payment stopped", Kind::PaymentStopped),
        ("Trial ending", Kind::TrialEnding { days: 3, ends: "21 December 2026".into() }),
        ("Trial over", Kind::TrialEnded),
        (
            "Plane stops soon",
            Kind::PlaneLapsing { address: "acme.fleetlayer.cloud".into(), on: "14 December 2026".into() },
        ),
        (
            "Plane suspended",
            Kind::PlaneSuspended {
                address: "acme.fleetlayer.cloud".into(),
                deleted_on: Some("13 January 2027".into()),
            },
        ),
        ("Plane failed", Kind::PlaneFailed { address: "acme.fleetlayer.cloud".into() }),
        (
            "Plane deleted soon",
            Kind::PlaneDeletionSoon { address: "acme.fleetlayer.cloud".into(), deleted_on: "13 January 2027".into() },
        ),
        ("Invitation", Kind::Invited { inviter: "Grace Hopper".into(), role: "member".into() }),
        ("Added to an organization", Kind::AddedToOrg { role: "admin".into() }),
        ("Removed from an organization", Kind::RemovedFromOrg),
        ("Account deleted", Kind::AccountDeleted { purge_on: "7 January 2027".into() }),
        (
            "Subscription ended with its organization",
            Kind::SubscriptionEndedWithOrg {
                org: "Acme".into(),
                plan: "Fleetlayer Cloud".into(),
                by: "Grace Hopper".into(),
                ended_on: "8 December 2026".into(),
            },
        ),
        ("Organization deleted", Kind::OrgDeleted { org: "Acme".into(), by: "Grace Hopper".into() }),
        (
            "CLI signed in",
            Kind::DeviceSignIn {
                client: "fleetlayer CLI on ada-laptop".into(),
                at: "1 December 2026, 09:41 UTC".into(),
            },
        ),
        ("Personal token created", Kind::TokenCreated { name: "Claude Code".into() }),
        ("Sign-in added", Kind::IdentityLinked { provider: "GitHub".into(), login: "ada".into() }),
        (
            "Billing owner changed by staff",
            Kind::BillingOwnerChanged {
                new_owner: "Grace Hopper".into(),
                reason: "Ada left the company; the admins asked for Grace.".into(),
            },
        ),
        (
            "Waitlist confirmation",
            Kind::WaitlistConfirm {
                confirm_url: "https://app.fleetlayer.ai/waitlist/confirm?t=sample".into(),
                leave_url: "https://app.fleetlayer.ai/waitlist/leave?t=sample".into(),
            },
        ),
        (
            "Waitlist: already on it",
            Kind::WaitlistAlready {
                about_url: "https://app.fleetlayer.ai/waitlist/confirm?t=sample".into(),
                leave_url: "https://app.fleetlayer.ai/waitlist/leave?t=sample".into(),
            },
        ),
        (
            "Beta invitation",
            Kind::BetaInvite {
                join_url: "https://app.fleetlayer.ai/join/sample".into(),
                days: 14,
                forges: vec!["google".into(), "github".into()],
            },
        ),
        ("Sign-in link", Kind::SignInLink { url: "https://app.fleetlayer.ai/auth/email/sample".into(), minutes: 15 }),
        ("Feedback, to the team", feedback()),
    ]
}

/// The team's email about feedback, as `crate::domain::feedback_email` writes it.
fn feedback() -> Kind {
    use crate::domain::feedback_email::{Item, email};
    let item = Item {
        kind: "request".into(),
        title: "Buildkite with Cypress".into(),
        description: "We run Cypress on Buildkite and want the agents to see the failed specs.".into(),
        from: Some("Ada <ada@example.com>".into()),
        account: "user:1".into(),
        channel: "web".into(),
        client: None,
        source: "user".into(),
        details: vec![],
    };
    let (subject, text) = email(&item, "https://app.fleetlayer.ai");
    Kind::Feedback { subject, text, reply_to: Some("ada@example.com".into()) }
}
