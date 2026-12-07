//! `org:set-billing-owner`: staff hand an organization's billing on when its billing owner can't (sc-10760), after
//! checking with its admins. Written to `admin_audit`, and the one it's taken from is emailed.

use laravel::console::{Console, clap, command};
use laravel::db;
use serde_json::json;

use super::staff::{organization, refuse, user_by};
use crate::notify::{self, Kind, To};

/// `org:set-billing-owner --org <slug> --user <email or login> --by <staff email> --reason <why>`: make a member the
/// organization's billing owner. Check with its admins first; `--reason` says who asked and why.
#[derive(clap::Parser)]
#[command(name = "org:set-billing-owner")]
pub struct OrgSetBillingOwner {
    /// The organization's slug.
    #[arg(long)]
    org: String,
    /// The member to make billing owner: their email address or forge login.
    #[arg(long)]
    user: String,
    /// The staff member doing it: their email address (a staff account).
    #[arg(long)]
    by: String,
    /// Who asked and why, for the audit log and the old owner's email.
    #[arg(long)]
    reason: String,
}

#[command]
impl OrgSetBillingOwner {
    async fn handle(self, console: &mut Console) -> laravel::Result<()> {
        let reason = self.reason.trim().to_string();
        if reason.is_empty() {
            return Err(refuse("give a --reason: who asked and why"));
        }
        let staff = user_by(&self.by).await?;
        if !staff.staff {
            return Err(refuse(format!("{} isn't staff", staff.email)));
        }
        let org = organization(&self.org).await?;
        let user = user_by(&self.user).await?;
        let (org_id, user_id, staff_id) = (org.id, user.id, staff.id);
        let member: Option<i64> =
            db::query!("SELECT id FROM memberships WHERE organization_id = {org_id} AND user_id = {user_id}")
                .scalar()
                .await?;
        if member.is_none() {
            return Err(refuse(format!("{} isn't a member of {}", user.email, org.slug)));
        }
        let old = crate::auth::billing_owner::of(org_id).await?;
        if old == Some(user_id) {
            console.line(format!("{} is already the billing owner of {}", user.email, org.slug));
            return Ok(());
        }
        let arguments = json!({ "organization": org.slug, "from": old, "to": user_id, "reason": reason }).to_string();
        let audit_id: i64 = db::transaction(async |tx| {
            db::query!(
                tx,
                "UPDATE organizations SET billing_owner_id = {user_id}, updated_at = now() WHERE id = {org_id}"
            )
            .update()
            .await?;
            db::query!(
                tx,
                "INSERT INTO admin_audit (user_id, client, tool, arguments, ok) \
                 VALUES ({staff_id}, 'console', 'org.set_billing_owner', {arguments}::jsonb, true) RETURNING id"
            )
            .scalar::<i64>()
            .await?
            .ok_or_else(|| laravel::Error::msg("no admin_audit id"))
        })
        .await?;
        if let Some(old) = old {
            let kind = Kind::BillingOwnerChanged { new_owner: user.name.clone(), reason };
            let key = format!("billing_owner_changed:{audit_id}");
            notify::queue(&kind, To::User(old), Some(org_id), &key).await?;
        }
        console.line(format!("{} is now the billing owner of {} (staff, by {})", user.email, org.slug, staff.email));
        Ok(())
    }
}
