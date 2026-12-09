//! What each email Fleetlayer sends says: every [`Kind`], rendered to a subject, plain text and HTML ([`render`]). The
//! outbox and delivery are in `notify::outbox`. From Fleetlayer (Apache-2.0, changed: the visual testing emails are
//! gone and the waitlist's confirmation is new).

/// Every email Fleetlayer sends to customers, with what it says.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum Kind {
    /// The subscription ended (cancelled, or Stripe ended it): the organization has no plan. A billing problem: it
    /// can't be turned off.
    SubscriptionEnded,
    /// Stripe stopped retrying a failed payment (`unpaid`): the organization counts as lapsed until the invoice is
    /// paid. Can't be turned off.
    PaymentStopped,
    /// The trial ends in `days` days, on `ends` ("21 December 2026"), and the organization has no plan yet.
    TrialEnding {
        days: i64,
        ends: String,
    },
    /// The trial is over and the organization has no plan.
    TrialEnded,
    /// The plane's cell failed (the provisioner says `failed`): the team is alerted by the cells heartbeat. To its
    /// admins, once per failure; can't be turned off.
    PlaneFailed {
        address: String,
    },
    /// The organization lapsed (no plan, or a payment that kept failing): its hosted plane at `address` is suspended
    /// on `on` ("14 December 2026") unless it chooses a plan. To its admins; can't be turned off.
    PlaneLapsing {
        address: String,
        on: String,
    },
    /// The plane was suspended; its data is deleted on `deleted_on`, when the provisioner has set a date.
    PlaneSuspended {
        address: String,
        deleted_on: Option<String>,
    },
    /// A week before a suspended plane's data is deleted, on `deleted_on`.
    PlaneDeletionSoon {
        address: String,
        deleted_on: String,
    },
    Invited {
        inviter: String,
        role: String,
    },
    AddedToOrg {
        role: String,
    },
    RemovedFromOrg,
    /// `client` is how the CLI names itself: `fleetlayer CLI on ada-laptop`.
    DeviceSignIn {
        client: String,
        at: String,
    },
    TokenCreated {
        name: String,
    },
    /// A sign-in with `provider` ("GitHub") as `login` was linked to the account because the provider vouched for one
    /// of its addresses. Can't be turned off.
    IdentityLinked {
        provider: String,
        login: String,
    },
    /// The person deleted their own account; what's left of it goes on `purge_on`. To the address it had. Can't be
    /// turned off.
    AccountDeleted {
        purge_on: String,
    },
    /// An admin, `by`, deleted organization `org`, which ended its `plan` subscription at once with no refund: a receipt
    /// to whoever gets its billing emails. Can't be turned off.
    SubscriptionEndedWithOrg {
        org: String,
        plan: String,
        by: String,
        ended_on: String,
    },
    /// An admin, `by`, deleted organization `org` the person was a member of. Can't be turned off.
    OrgDeleted {
        org: String,
        by: String,
    },
    /// Staff made `new_owner` the organization's billing owner, after checking with its admins, for `reason`: to the
    /// one it was taken from. Can't be turned off.
    BillingOwnerChanged {
        new_owner: String,
        reason: String,
    },
    /// Someone joined the waitlist: the link that confirms the address (double opt-in), and the one that takes them
    /// off it. To an address, not an account.
    WaitlistConfirm {
        confirm_url: String,
        leave_url: String,
    },
    /// A confirmed address asked to join again: it's on the list already. Fresh links to answer the optional questions
    /// and to leave (they replace the old ones). To an address, not an account.
    WaitlistAlready {
        about_url: String,
        leave_url: String,
    },
    /// Staff invited an address to the beta: the link that makes its account. To an address, not an account.
    BetaInvite {
        join_url: String,
        days: i32,
        /// The providers sign-in offers here besides a link by email (`auth::sign_in::forges`): the email names only
        /// those. Missing from an invitation queued before it existed, which then names none.
        #[serde(default)]
        forges: Vec<String>,
    },
    /// Someone asked for a sign-in link by email. Security: it can't be turned off.
    SignInLink {
        url: String,
        minutes: i32,
    },
    /// To the team (`FLEETLAYER_TEAM_EMAIL`): someone signed up. Plain text; replying reaches them.
    NewSignup {
        subject: String,
        text: String,
        reply_to: String,
    },
    /// To the team: an agent or a person sent feedback (`crate::domain::feedback_email`). Plain text; replying
    /// reaches the sender when they have an account.
    Feedback {
        subject: String,
        text: String,
        reply_to: Option<String>,
    },
}

impl Kind {
    /// The name the outbox and the staff page use.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::SubscriptionEnded => "subscription_ended",
            Self::PaymentStopped => "payment_stopped",
            Self::TrialEnding { .. } => "trial_ending",
            Self::TrialEnded => "trial_ended",
            Self::PlaneFailed { .. } => "plane_failed",
            Self::PlaneLapsing { .. } => "plane_lapsing",
            Self::PlaneSuspended { .. } => "plane_suspended",
            Self::PlaneDeletionSoon { .. } => "plane_deletion_soon",
            Self::Invited { .. } => "invited",
            Self::AddedToOrg { .. } => "added_to_org",
            Self::RemovedFromOrg => "removed_from_org",
            Self::DeviceSignIn { .. } => "device_sign_in",
            Self::TokenCreated { .. } => "token_created",
            Self::IdentityLinked { .. } => "identity_linked",
            Self::BillingOwnerChanged { .. } => "billing_owner_changed",
            Self::OrgDeleted { .. } => "org_deleted",
            Self::SubscriptionEndedWithOrg { .. } => "subscription_ended_with_org",
            Self::AccountDeleted { .. } => "account_deleted",
            Self::WaitlistConfirm { .. } => "waitlist_confirm",
            Self::WaitlistAlready { .. } => "waitlist_already",
            Self::BetaInvite { .. } => "beta_invite",
            Self::SignInLink { .. } => "sign_in_link",
            Self::NewSignup { .. } => "new_signup",
            Self::Feedback { .. } => "feedback",
        }
    }

    /// Where a reply goes when it isn't the support address.
    #[must_use]
    pub fn reply_to(&self) -> Option<&str> {
        match self {
            Self::NewSignup { reply_to, .. } => Some(reply_to),
            Self::Feedback { reply_to, .. } => reply_to.as_deref(),
            _ => None,
        }
    }
}

/// An email ready to send.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Rendered {
    pub subject: String,
    pub text: String,
    pub html: String,
}

/// What an email is about: the organization (by name and slug) when it has one.
#[derive(Debug, Clone)]
pub struct About<'a> {
    pub org_name: &'a str,
    pub org_slug: &'a str,
    pub app_url: &'a str,
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A paragraph that starts with this is a line to copy: monospace in a box in the HTML, on its own line in the text.
const COPY: &str = "copy:";

/// The email's HTML: its paragraphs and one button, in a plain single column, and with `footer` the "Questions? Reply
/// to this email." line under it.
fn html(subject: &str, paragraphs: &[String], button: (&str, &str), footer: bool) -> String {
    let body: String = paragraphs
        .iter()
        .map(|p| match p.strip_prefix(COPY) {
            Some(line) => format!(
                "<pre style=\"margin:0 0 16px;padding:12px 14px;background:#f1f5f9;border:1px solid #e2e8f0;\
                 border-radius:6px;font-family:'JetBrains Mono',ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;font-size:14px;\
                 line-height:1.4;color:#0f172a;white-space:pre-wrap;word-break:break-word\">{}</pre>",
                escape(line)
            ),
            None => {
                format!("<p style=\"margin:0 0 16px;font-size:15px;line-height:1.5;color:#1f2937\">{}</p>", escape(p))
            }
        })
        .collect();
    let footer = if footer {
        "<p style=\"max-width:560px;margin:16px auto 0;font-size:12px;color:#64748b;\
         font-family:Inter,-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,Helvetica,Arial,sans-serif\">Questions? Reply to this email.</p>"
    } else {
        ""
    };
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>{title}</title></head>\
         <body style=\"margin:0;padding:24px;background:#f8fafc\">\
         <div style=\"max-width:560px;margin:0 auto;padding:32px;background:#ffffff;border:1px solid #e2e8f0;\
         border-radius:8px;font-family:Inter,-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,Helvetica,Arial,sans-serif\">\
         <p style=\"margin:0 0 24px;font-size:15px;font-weight:600;color:#0f172a\">Fleetlayer</p>{body}\
         <p style=\"margin:24px 0 0\"><a href=\"{url}\" style=\"display:inline-block;padding:10px 16px;\
         background:#2563eb;color:#ffffff;border-radius:6px;font-size:14px;font-weight:600;text-decoration:none\">\
         {label}</a></p></div>{footer}</body></html>",
        url = escape(button.1),
        title = escape(subject),
        label = escape(button.0),
    )
}

fn text(paragraphs: &[String], button: (&str, &str), footer: bool) -> String {
    let lines: Vec<&str> = paragraphs.iter().map(|p| p.strip_prefix(COPY).unwrap_or(p)).collect();
    let mut out = lines.join("\n\n");
    out.push_str(&format!("\n\n{}: {}\n", button.0, button.1));
    if footer {
        out.push_str("\nQuestions? Reply to this email.\n");
    }
    out
}

/// Render an email.
#[must_use]
pub fn render(kind: &Kind, about: &About<'_>) -> Rendered {
    if let Kind::NewSignup { subject, text, .. } | Kind::Feedback { subject, text, .. } = kind {
        let html = format!("<pre style=\"font: 14px/1.5 sans-serif; white-space: pre-wrap\">{}</pre>", escape(text));
        return Rendered { subject: subject.clone(), text: text.clone(), html };
    }
    let footer = true;
    let org = about.org_name;
    let billing = format!("{}/{}/billing", about.app_url, about.org_slug);
    let (subject, paragraphs, button): (String, Vec<String>, (String, String)) = match kind {
        Kind::SubscriptionEnded => (
            format!("{org}'s Fleetlayer subscription has ended"),
            vec![
                format!("{org}'s subscription has ended, so it has no plan now and nothing more is charged."),
                "It needs a plan before it starts anything new. You can choose one on the billing page.".to_string(),
            ],
            ("Open billing".into(), billing),
        ),
        Kind::PaymentStopped => (
            format!("We couldn't take payment for {org} on Fleetlayer"),
            vec![
                format!(
                    "The payment for {org}'s subscription failed, and each retry failed too, so we've stopped trying."
                ),
                "Until the open invoice is paid, it can't start anything new. Update the card and pay the invoice \
                 under Manage billing on the billing page."
                    .to_string(),
            ],
            ("Open billing".into(), billing),
        ),
        Kind::TrialEnding { days, ends } => (
            match days {
                0 => format!("{org}'s Fleetlayer trial ends today"),
                1 => format!("{org}'s Fleetlayer trial ends tomorrow"),
                _ => format!("{org}'s Fleetlayer trial ends in {days} days"),
            },
            vec![
                format!("{org}'s trial ends on {ends}, and it has no plan yet."),
                "After the trial it needs a plan before it starts anything new. You can choose one on the billing \
                 page."
                    .to_string(),
            ],
            ("Choose a plan".into(), billing),
        ),
        Kind::TrialEnded => (
            format!("{org}'s Fleetlayer trial is over"),
            vec![
                format!("{org}'s trial is over, and it has no plan."),
                "It needs a plan before it starts anything new. You can choose one on the billing page.".to_string(),
            ],
            ("Choose a plan".into(), billing),
        ),
        Kind::PlaneFailed { address } => (
            format!("{org}'s hosted plane has a problem"),
            vec![
                format!("{org}'s hosted plane at {address} failed on our side. Our team has been alerted and is looking into it."),
                "You don't need to do anything. Write to support@fleetlayer.ai with any questions.".to_string(),
            ],
            (format!("Open {org}"), format!("{}/{}", about.app_url, about.org_slug)),
        ),
        Kind::PlaneLapsing { address, on } => (
            format!("{org}'s hosted plane stops on {on}"),
            vec![
                format!("{org} has no paid plan now, so its hosted plane at {address} will be suspended on {on}."),
                "Choose a plan before then and it keeps running. A suspended plane keeps its data for 30 days, and \
                 choosing a plan in that time starts it again."
                    .to_string(),
            ],
            ("Choose a plan".into(), billing),
        ),
        Kind::PlaneSuspended { address, deleted_on } => (
            format!("{org}'s hosted plane is suspended"),
            vec![
                format!("{org}'s hosted plane at {address} is suspended because {org} has no paid plan."),
                match deleted_on {
                    Some(on) => format!("Its data is kept until {on}, then deleted. Choose a plan before then and it starts again."),
                    None => "Its data is kept for 30 days, then deleted. Choose a plan before then and it starts again."
                        .to_string(),
                },
            ],
            ("Choose a plan".into(), billing),
        ),
        Kind::PlaneDeletionSoon { address, deleted_on } => (
            format!("{org}'s hosted plane will be deleted on {deleted_on}"),
            vec![
                format!("{org}'s hosted plane at {address} has been suspended for a while. Its data will be deleted on {deleted_on}, and that can't be undone."),
                "Choose a plan before then and it starts again with everything in it.".to_string(),
            ],
            ("Choose a plan".into(), billing),
        ),
        Kind::Invited { inviter, role } => (
            format!("{inviter} invited you to {org} on Fleetlayer"),
            vec![format!(
                "{inviter} invited you to join {org} on Fleetlayer as {}. Sign in with this email address, or with GitHub, \
                 and accept it there within {} days.",
                article(role),
                crate::auth::invitations::DAYS
            )],
            ("See the invitation".into(), about.app_url.to_string()),
        ),
        Kind::AddedToOrg { role } => (
            format!("You joined {org} on Fleetlayer"),
            vec![format!("You're now {} of {org} on Fleetlayer.", article(role))],
            (format!("Open {org}"), format!("{}/{}", about.app_url, about.org_slug)),
        ),
        Kind::RemovedFromOrg => (
            format!("You were removed from {org} on Fleetlayer"),
            vec![format!("You're no longer a member of {org} on Fleetlayer. Its admins can add you again.")],
            ("Open Fleetlayer".into(), about.app_url.to_string()),
        ),
        Kind::DeviceSignIn { client, at } => (
            "The Fleetlayer CLI signed in as you".to_string(),
            vec![
                format!("{client} signed in to your Fleetlayer account at {at}."),
                "If that wasn't you, revoke it on your account page.".to_string(),
            ],
            ("Account".into(), format!("{}/account", about.app_url)),
        ),
        // Rendered as plain text above.
        Kind::NewSignup { subject, text, .. } | Kind::Feedback { subject, text, .. } => {
            (subject.clone(), vec![text.clone()], (String::new(), String::new()))
        }
        Kind::TokenCreated { name } => (
            format!("A new Fleetlayer token: {name}"),
            vec![
                format!("A personal token named \"{name}\" was created for your Fleetlayer account."),
                "If you didn't create it, delete it now.".to_string(),
            ],
            ("Account".into(), format!("{}/account", about.app_url)),
        ),
        Kind::IdentityLinked { provider, login } => (
            format!("{provider} sign-in added to your Fleetlayer account"),
            vec![
                format!(
                    "Signing in with {provider} as {login} now opens your Fleetlayer account, because {provider} \
                     confirmed it holds your address."
                ),
                "If that wasn't you, email support@fleetlayer.ai and we'll remove it.".to_string(),
            ],
            ("Account".into(), format!("{}/account", about.app_url)),
        ),
        Kind::AccountDeleted { purge_on } => (
            "Your Fleetlayer account was deleted".to_string(),
            vec![
                "You deleted your Fleetlayer account. You've left your organizations, your sign-ins and tokens no \
                 longer work, and organizations only you belonged to were deleted with it."
                    .to_string(),
                format!("What's left of the account is erased on {purge_on}."),
                "If you didn't do this, email support@fleetlayer.ai straight away.".to_string(),
            ],
            ("Email support".into(), "mailto:support@fleetlayer.ai".to_string()),
        ),
        Kind::SubscriptionEndedWithOrg { org, plan, by, ended_on } => (
            format!("{org}'s {plan} subscription has ended"),
            vec![
                format!(
                    "{by} deleted {org} from Fleetlayer, which ended its {plan} subscription on {ended_on}. You won't \
                     be charged again. The rest of the period isn't refunded."
                ),
                "Past invoices stay available from Stripe's receipts. If you didn't expect this, email \
                 support@fleetlayer.ai."
                    .to_string(),
            ],
            ("Email support".into(), "mailto:support@fleetlayer.ai".to_string()),
        ),
        Kind::OrgDeleted { org, by } => (
            format!("{org} was deleted from Fleetlayer"),
            vec![
                format!("{by}, an admin of {org}, deleted it. You're no longer a member, and its invitations are gone."),
                "If you didn't expect this, talk to them, or email support@fleetlayer.ai.".to_string(),
            ],
            ("Open Fleetlayer".into(), about.app_url.to_string()),
        ),
        Kind::BillingOwnerChanged { new_owner, reason } => (
            format!("{new_owner} is now the billing owner of {org}"),
            vec![
                format!(
                    "Fleetlayer support made {new_owner} the billing owner of {org} on Fleetlayer, after checking with \
                     its admins. The reason given: {reason}"
                ),
                "If you didn't expect this, email support@fleetlayer.ai.".to_string(),
            ],
            (format!("Open {org}"), format!("{}/{}", about.app_url, about.org_slug)),
        ),
        Kind::WaitlistConfirm { confirm_url, leave_url } => (
            "Confirm your place on the Fleetlayer waitlist".to_string(),
            vec![
                "Someone, hopefully you, asked to join the waitlist for hosted Fleetlayer with this address. Confirm it \
                 and we'll email you when it opens. If it wasn't you, ignore this email: an address nobody confirms \
                 is deleted after a week."
                    .to_string(),
                "We keep your email address and anything you told us on the form, and use them only to tell you about \
                 hosted Fleetlayer."
                    .to_string(),
                format!("To leave the waitlist and delete everything we keep about you: {leave_url}"),
            ],
            ("Confirm my address".into(), confirm_url.clone()),
        ),
        Kind::WaitlistAlready { about_url, leave_url } => (
            "You're already on the Fleetlayer waitlist".to_string(),
            vec![
                "Someone, hopefully you, asked to join the waitlist for hosted Fleetlayer with this address. It's on \
                 the list and confirmed already, so there's nothing to do: we'll email you when it opens."
                    .to_string(),
                format!("To leave the waitlist and delete everything we keep about you: {leave_url}"),
            ],
            ("Tell us how you run your agents".into(), about_url.clone()),
        ),
        Kind::BetaInvite { join_url, days, forges } => (
            "You're invited to hosted Fleetlayer".to_string(),
            vec![
                "You're invited to the hosted Fleetlayer beta: we run the control plane for your agents, and \
                 Fleetlayer stays open source."
                    .to_string(),
                format!(
                    "Open the link to make your account: sign in with {}. It works once, for {days} days. Not you, or \
                     not interested? Ignore this email.",
                    super::sign_in_ways(forges)
                ),
            ],
            ("Make my account".into(), join_url.clone()),
        ),
        Kind::SignInLink { url, minutes } => (
            "Your Fleetlayer sign-in link".to_string(),
            vec![
                format!("Here's your link to sign in to Fleetlayer. It works once, for {minutes} minutes."),
                "If you didn't ask for it, ignore this email: nobody can sign in without the link.".to_string(),
            ],
            ("Sign in".into(), url.clone()),
        ),
    };
    let button = (button.0.as_str(), button.1.as_str());
    Rendered { text: text(&paragraphs, button, footer), html: html(&subject, &paragraphs, button, footer), subject }
}

/// A role as the emails name it, with its article: "an admin", "a member", "a read-only member" (as the app's
/// invitations banner says it).
fn article(role: &str) -> String {
    match role.to_lowercase().as_str() {
        "read" => "a read-only member".to_string(),
        r if r.starts_with(['a', 'e', 'i', 'o', 'u']) => format!("an {r}"),
        r => format!("a {r}"),
    }
}

pub use super::samples::samples;
