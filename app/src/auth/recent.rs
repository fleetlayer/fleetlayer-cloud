//! A recent sign-in (sc-10849): deleting an account or an organization needs one from the last [`MINUTES`], so a
//! session left open, or taken, can't do it alone. Each sign-in records its time in the session ([`signed_in`]); the
//! deletes answer 428 without a recent one, and the app offers to sign in again and come back.

use laravel::session::Session;

/// How recent a sign-in must be.
pub const MINUTES: i64 = 10;

/// The session key holding the sign-in time (seconds).
pub const KEY: &str = "auth.signed_in_at";

/// Records that the session's person signed in now. Call it after `auth.login`, which starts a new session.
pub fn signed_in(session: &Session) {
    session.put(KEY, laravel::now().timestamp().as_second());
}

/// 428 unless the session's sign-in is from the last [`MINUTES`].
///
/// # Errors
/// The 428, saying to sign in again.
pub fn require(session: &Session) -> laravel::Result<()> {
    let at = session.get::<i64>(KEY).unwrap_or(0);
    if laravel::now().timestamp().as_second() - at <= MINUTES * 60 {
        return Ok(());
    }
    Err(laravel::abort_with(428, format!("sign in again first: this needs a sign-in from the last {MINUTES} minutes")))
}
