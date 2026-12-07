//! Who an organization's invitation is for: an email address or a GitHub login, and the account it names when one
//! exists. Split from `invitations` (sc-10757).

use laravel::db;

use crate::forge::ForgeKind;

/// Who an invitation is for: an email address, or a login on a forge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Invitee {
    Email(String),
    Login(ForgeKind, String),
}

impl Invitee {
    /// `someone@example.com`, `@octocat` or `octocat` (a GitHub login).
    ///
    /// # Errors
    /// A message when it's neither.
    pub fn parse(input: &str) -> Result<Self, String> {
        let s = input.trim();
        if s.contains('@') && !s.starts_with('@') {
            let (local, domain) = s.split_once('@').unwrap_or_default();
            if local.is_empty() || !domain.contains('.') || s.contains(char::is_whitespace) {
                return Err(format!("{s:?} isn't an email address"));
            }
            return Ok(Self::Email(s.to_lowercase()));
        }
        let login = s.trim_start_matches('@');
        let valid = !login.is_empty()
            && login.len() <= 39
            && login.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            && !login.starts_with('-');
        if valid {
            Ok(Self::Login(ForgeKind::Github, login.to_string()))
        } else {
            Err(format!("{s:?} isn't an email address or GitHub login"))
        }
    }

    /// The account it's for when one exists already: a verified email, or a login on github.com.
    ///
    /// # Errors
    /// On a database error.
    pub async fn account(&self) -> laravel::Result<Option<i64>> {
        match self {
            Self::Email(e) => db::query!(
                "SELECT id FROM users WHERE lower(email) = {e} AND email_verified_at IS NOT NULL ORDER BY id LIMIT 1"
            )
            .scalar()
            .await,
            Self::Login(f, l) => {
                let (forge, login) = (f.as_str(), l.to_lowercase());
                db::query!(
                    "SELECT user_id FROM identities WHERE forge = {forge} AND site = '' AND lower(login) = {login} \
                     ORDER BY id LIMIT 1"
                )
                .scalar()
                .await
            }
        }
    }
}
