//! Memberships of organizations: made at sign-up (`source = created`), by an invitation or by staff. From Fleetlayer
//! (Apache-2.0, changed: the memberships that followed repository permissions are gone).

use super::Role;

/// A membership was added, changed or removed (role `None`), for the member's notice.
#[derive(laravel::event::Event, Clone, Debug)]
pub struct MembershipChanged {
    pub organization_id: i64,
    pub user_id: i64,
    pub role: Option<Role>,
    /// When the membership changed (milliseconds), fixed at dispatch: the notice's dedupe key, so a retried listener
    /// doesn't send it twice.
    pub changed_at: i64,
}

impl MembershipChanged {
    #[must_use]
    pub fn now(organization_id: i64, user_id: i64, role: Option<Role>) -> Self {
        Self { organization_id, user_id, role, changed_at: laravel::now().timestamp().as_millisecond() }
    }
}
