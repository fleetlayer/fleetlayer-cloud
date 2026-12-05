//! What each email Fleetlayer sends says: every [`Kind`], rendered to a subject, plain text and HTML ([`render`]). The
//! outbox and delivery are in `notify::outbox`. From Fleetlayer (Apache-2.0, changed: the visual testing emails are
//! gone and the waitlist's confirmation is new).

use crate::billing::CREDIT_PACK;

/// Why automatic packs stopped.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum Paused {
    Declined(String),
    LimitReached(i32),
}

/// Every email Fleetlayer sends to customers, with what it says.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum Kind {
    /// 80% or 95% of the plan's credits used this month.
    CreditsLow {
        percent: u8,
        left: i64,
        total: i64,
        renews: String,
        next: String,
    },
    /// A week before a staff override of the monthly credits ends (`domain::credit_overrides`): back to the plan's.
    CreditOverrideEnding {
        label: String,
        credits: i64,
        until: String,
        plan: String,
        plan_credits: i64,
    },
    /// The plan's credits and packs are used up: usage fails with "out of credits".
    OutOfCredits {
        plan: String,
        renews: String,
        packs: bool,
    },
    /// Automatic packs bought one.
    PackBought {
        packs_this_month: i64,
        limit: i32,
        invoice_url: Option<String>,
    },
    AutoBuyPaused(Paused),
    PlanChanged {
        from: String,
        to: String,
    },
    Welcome {
        name: String,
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
    /// Someone joined the waitlist: the link that confirms the address (double opt-in), and the one that takes them
    /// off it. To an address, not an account.
    WaitlistConfirm {
        confirm_url: String,
        leave_url: String,
    },
    /// Staff invited an address to the beta: the link that makes its account. To an address, not an account.
    BetaInvite {
        join_url: String,
        days: i32,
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
}

impl Kind {
    /// The name the outbox and the staff page use.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::CreditsLow { .. } => "credits_low",
            Self::CreditOverrideEnding { .. } => "credit_override_ending",
            Self::OutOfCredits { .. } => "out_of_credits",
            Self::PackBought { .. } => "pack_bought",
            Self::AutoBuyPaused(_) => "auto_buy_paused",
            Self::PlanChanged { .. } => "plan_changed",
            Self::Welcome { .. } => "welcome",
            Self::Invited { .. } => "invited",
            Self::AddedToOrg { .. } => "added_to_org",
            Self::RemovedFromOrg => "removed_from_org",
            Self::DeviceSignIn { .. } => "device_sign_in",
            Self::TokenCreated { .. } => "token_created",
            Self::WaitlistConfirm { .. } => "waitlist_confirm",
            Self::BetaInvite { .. } => "beta_invite",
            Self::SignInLink { .. } => "sign_in_link",
            Self::NewSignup { .. } => "new_signup",
        }
    }

    /// Where a reply goes when it isn't the support address.
    #[must_use]
    pub fn reply_to(&self) -> Option<&str> {
        match self {
            Self::NewSignup { reply_to, .. } => Some(reply_to),
            _ => None,
        }
    }

    /// Which preference can turn it off, if any.
    #[must_use]
    pub const fn preference(&self) -> Option<Preference> {
        match self {
            Self::CreditsLow { .. } => Some(Preference::LowCredits),
            Self::PackBought { .. } | Self::PlanChanged { .. } => Some(Preference::Receipts),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preference {
    LowCredits,
    Receipts,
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

fn n(v: i64) -> String {
    let s = v.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if v < 0 { format!("-{out}") } else { out }
}

fn money(cents: i64) -> String {
    if cents % 100 == 0 { format!("${}", cents / 100) } else { format!("${}.{:02}", cents / 100, cents % 100) }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A paragraph that starts with this is a line to copy: monospace in a box in the HTML, on its own line in the text.
const COPY: &str = "copy:";

/// The email's HTML: its paragraphs and one button, in a plain single column, and with `footer` the "Questions? Reply
/// to this email." line under it.
fn html(paragraphs: &[String], button: (&str, &str), footer: bool) -> String {
    let body: String = paragraphs
        .iter()
        .map(|p| match p.strip_prefix(COPY) {
            Some(line) => format!(
                "<pre style=\"margin:0 0 16px;padding:12px 14px;background:#f1f5f9;border:1px solid #e2e8f0;\
                 border-radius:6px;font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;font-size:14px;\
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
         font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,sans-serif\">Questions? Reply to this email.</p>"
    } else {
        ""
    };
    format!(
        "<!doctype html><html><body style=\"margin:0;padding:24px;background:#f8fafc\">\
         <div style=\"max-width:560px;margin:0 auto;padding:32px;background:#ffffff;border:1px solid #e2e8f0;\
         border-radius:8px;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,sans-serif\">\
         <p style=\"margin:0 0 24px;font-size:15px;font-weight:600;color:#0f172a\">Fleetlayer</p>{body}\
         <p style=\"margin:24px 0 0\"><a href=\"{url}\" style=\"display:inline-block;padding:10px 16px;\
         background:#2563eb;color:#ffffff;border-radius:6px;font-size:14px;font-weight:600;text-decoration:none\">\
         {label}</a></p></div>{footer}</body></html>",
        url = escape(button.1),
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
    if let Kind::NewSignup { subject, text, .. } = kind {
        let html = format!("<pre style=\"font: 14px/1.5 sans-serif; white-space: pre-wrap\">{}</pre>", escape(text));
        return Rendered { subject: subject.clone(), text: text.clone(), html };
    }
    // The credit override's reminder already asks for a reply in its body
    let footer = !matches!(kind, Kind::CreditOverrideEnding { .. });
    let org = about.org_name;
    let billing = format!("{}/{}/billing", about.app_url, about.org_slug);
    let (subject, paragraphs, button): (String, Vec<String>, (String, String)) = match kind {
        Kind::CreditsLow { percent, left, total, renews, next } => (
            format!("{org} has used {percent}% of this month's Fleetlayer credits"),
            vec![
                format!("{org} has {} of its {} credits left this month. They renew on {renews}.", n(*left), n(*total)),
                next.clone(),
            ],
            ("Open billing".into(), billing),
        ),
        Kind::CreditOverrideEnding { label, credits, until, plan, plan_credits } => (
            format!("{org}'s extra Fleetlayer credits run until {until}"),
            vec![
                format!(
                    "{org} has {} credits a month from Fleetlayer ({label}) until {until}. After that it's back to the {plan} \
                     plan's {} credits a month.",
                    n(*credits),
                    n(*plan_credits)
                ),
                "If you still need more, reply to this email and tell us about your project. Otherwise there's nothing \
                 to do."
                    .to_string(),
            ],
            ("Open billing".into(), billing),
        ),
        Kind::OutOfCredits { plan, renews, packs } => (
            format!("{org} is out of Fleetlayer credits"),
            vec![
                format!(
                    "{org} has used this month's credits on the {plan} plan and has no pack credits left. Usage \
                     fails with an \"out of credits\" error until the credits renew on {renews}."
                ),
                if *packs {
                    "Buy a credit pack, or turn on automatic packs, on the billing page.".to_string()
                } else {
                    "Team includes 1,000,000 credits a month. Upgrade on the billing page.".to_string()
                },
            ],
            ("Open billing".into(), billing),
        ),
        Kind::PackBought { packs_this_month, limit, invoice_url } => (
            format!("Fleetlayer bought a credit pack for {org}"),
            vec![
                format!(
                    "Credits were running low, so Fleetlayer bought a pack of {} credits for {} with {org}'s default card.",
                    n(CREDIT_PACK.credits),
                    money(CREDIT_PACK.price_cents)
                ),
                format!("That's {packs_this_month} of the {limit} automatic packs allowed this month."),
            ],
            match invoice_url {
                Some(url) => ("View the invoice".into(), url.clone()),
                None => ("Open billing".into(), billing),
            },
        ),
        Kind::AutoBuyPaused(Paused::Declined(reason)) => (
            format!("A Fleetlayer credit pack for {org} was declined"),
            vec![
                format!("The card was declined ({reason}), so automatic credit packs are paused."),
                "Update the card on the Payment methods tab, then save the automatic pack limit on the Plan tab to \
                 turn them back on."
                    .to_string(),
            ],
            ("Payment methods".into(), format!("{billing}/payment-methods")),
        ),
        Kind::AutoBuyPaused(Paused::LimitReached(limit)) => (
            format!("{org} reached its limit of automatic credit packs"),
            vec![
                format!("Fleetlayer has bought {limit} credit packs this month, the limit you set, so it won't buy more."),
                "When the credits run out, usage stops. Raise the limit or buy a pack on the billing page."
                    .to_string(),
            ],
            ("Open billing".into(), billing),
        ),
        Kind::PlanChanged { from, to } => (
            format!("{org} is now on the {to} plan"),
            vec![format!("{org} moved from the {from} plan to the {to} plan. The change applies now.")],
            ("Open billing".into(), billing),
        ),
        Kind::Welcome { name } => (
            "Welcome to Fleetlayer".to_string(),
            vec![format!("Hi {name}, you're signed in to Fleetlayer.")],
            ("Open Fleetlayer".into(), format!("{}/{}", about.app_url, about.org_slug).trim_end_matches('/').to_string()),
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
        Kind::NewSignup { subject, text, .. } => (subject.clone(), vec![text.clone()], (String::new(), String::new())),
        Kind::TokenCreated { name } => (
            format!("A new Fleetlayer token: {name}"),
            vec![
                format!("A personal token named \"{name}\" was created for your Fleetlayer account."),
                "If you didn't create it, delete it now.".to_string(),
            ],
            ("Account".into(), format!("{}/account", about.app_url)),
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
        Kind::BetaInvite { join_url, days } => (
            "You're invited to hosted Fleetlayer".to_string(),
            vec![
                "You're invited to the hosted Fleetlayer beta: we run the control plane for your agents, and \
                 Fleetlayer stays open source."
                    .to_string(),
                format!(
                    "Open the link to make your account: sign in with Google, GitHub or a link by email. It works once, \
                     for {days} days. Not you, or not interested? Ignore this email."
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
    Rendered { text: text(&paragraphs, button, footer), html: html(&paragraphs, button, footer), subject }
}

fn article(role: &str) -> String {
    let role = role.to_lowercase();
    if role.starts_with(['a', 'e', 'i', 'o', 'u']) { format!("an {role}") } else { format!("a {role}") }
}

/// Every template with sample data, for the staff preview page and the snapshot tests.
#[must_use]
pub fn samples() -> Vec<(&'static str, Kind)> {
    let renews = "1 January 2027".to_string();
    vec![
        ("Credits low (80%)", Kind::CreditsLow {
            percent: 80,
            left: 200_000,
            total: 1_000_000,
            renews: renews.clone(),
            next: "When they run out, Fleetlayer buys a pack of 500,000 credits for $15 with the default card, up to 4 \
                   packs this month."
                .into(),
        }),
        ("Credits low (95%, Free)", Kind::CreditsLow {
            percent: 95,
            left: 1_250,
            total: 25_000,
            renews: renews.clone(),
            next: "When they run out, usage stops until the credits renew. Team includes 1,000,000 credits a month."
                .into(),
        }),
        ("Extra credits ending", Kind::CreditOverrideEnding {
            label: "Trial".into(),
            credits: 3_000_000,
            until: "1 June 2027".into(),
            plan: "Free".into(),
            plan_credits: 25_000,
        }),
        ("Out of credits (Free)", Kind::OutOfCredits { plan: "Free".into(), renews: renews.clone(), packs: false }),
        ("Out of credits (Team)", Kind::OutOfCredits { plan: "Team".into(), renews, packs: true }),
        ("Pack bought", Kind::PackBought {
            packs_this_month: 1,
            limit: 4,
            invoice_url: Some("https://invoice.stripe.com/i/acct_test/sample".into()),
        }),
        ("Automatic packs paused (declined)", Kind::AutoBuyPaused(Paused::Declined("your card has insufficient funds".into()))),
        ("Automatic packs paused (limit)", Kind::AutoBuyPaused(Paused::LimitReached(4))),
        ("Plan changed", Kind::PlanChanged { from: "Free".into(), to: "Team".into() }),
        ("Welcome", Kind::Welcome { name: "Ada".into() }),
        ("Invitation", Kind::Invited { inviter: "Grace Hopper".into(), role: "member".into() }),
        ("Added to an organization", Kind::AddedToOrg { role: "admin".into() }),
        ("Removed from an organization", Kind::RemovedFromOrg),
        ("CLI signed in", Kind::DeviceSignIn {
            client: "fleetlayer CLI on ada-laptop".into(),
            at: "1 December 2026, 09:41 UTC".into(),
        }),
        ("Personal token created", Kind::TokenCreated { name: "Claude Code".into() }),
        ("Waitlist confirmation", Kind::WaitlistConfirm {
            confirm_url: "https://app.fleetlayer.ai/waitlist/confirm?t=sample".into(),
            leave_url: "https://app.fleetlayer.ai/waitlist/leave?t=sample".into(),
        }),
        ("Beta invitation", Kind::BetaInvite { join_url: "https://app.fleetlayer.ai/join/sample".into(), days: 14 }),
        ("Sign-in link", Kind::SignInLink { url: "https://app.fleetlayer.ai/auth/email/sample".into(), minutes: 15 }),
    ]
}
