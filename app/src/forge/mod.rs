//! GitHub sign-in: who someone is, as GitHub says. Starting from Fleetlayer's forge module (Apache-2.0, changed: only
//! the sign-in identity is kept; GitLab, repositories, the GitHub App and its webhooks are gone).

pub mod github;

/// A sign-in provider's name as stored (`identities.forge`). GitHub is the only one today; another provider is a new
/// variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ForgeKind {
    Github,
}

impl ForgeKind {
    pub const ALL: [Self; 1] = [Self::Github];

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Github => "github",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// The provider's name for people.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Github => "GitHub",
        }
    }
}

/// GitHub's web address: the framework's `GITHUB_URL` (its social login signs in there), github.com unless a test
/// points it at a stub (refused in production, [`check_github`]).
#[must_use]
pub fn github_web() -> String {
    laravel::config().social.github_url.trim().trim_end_matches('/').to_string()
}

/// GitHub's API, as the framework's social login finds it: api.github.com for github.com, else the server's `/api/v3`.
#[must_use]
pub fn github_api() -> String {
    let web = github_web();
    if web.eq_ignore_ascii_case("https://github.com") {
        "https://api.github.com".to_string()
    } else {
        format!("{web}/api/v3")
    }
}

/// Boot check: only testing and local may point `GITHUB_URL` anywhere but github.com, so production can never sign
/// people in against another server.
///
/// # Errors
/// When `GITHUB_URL` isn't github.com outside testing and local.
pub fn check_github(config: &laravel::config::Config) -> laravel::Result<()> {
    let web = config.social.github_url.trim().trim_end_matches('/');
    let development =
        matches!(config.app.env, laravel::config::app::Environment::Local | laravel::config::app::Environment::Testing);
    if web.eq_ignore_ascii_case("https://github.com") || development {
        return Ok(());
    }
    Err(laravel::Error::msg(format!(
        "GITHUB_URL is {web}: only testing and local may use a GitHub other than github.com"
    )))
}

/// Someone who signed in with GitHub.
#[derive(Debug, Clone)]
pub struct Identity {
    pub forge: ForgeKind,
    /// GitHub's permanent user ID.
    pub id: String,
    pub login: String,
    pub name: Option<String>,
    pub avatar_url: Option<String>,
    /// Verified addresses, primary first, lowercased.
    pub verified_emails: Vec<String>,
    /// Where the account lives: '' for github.com.
    pub site: String,
}

impl Identity {
    /// The addresses this sign-in proves the person owns.
    #[must_use]
    pub fn trusted_emails(&self) -> &[String] {
        if self.site.is_empty() { &self.verified_emails } else { &[] }
    }
}

/// What a sign-in learns.
#[derive(Debug, Clone)]
pub struct SignIn {
    pub identity: Identity,
}
