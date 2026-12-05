//! Creating an organization: the person who creates it is its admin. From VisualCI (Apache-2.0, changed: no projects).
//! At most five a day for anyone but staff (their own organization, made at sign-up, doesn't count).

use laravel::auth::Authenticated;
use laravel::db;
use laravel::prelude::*;
use serde_json::{Value, json};

use super::Role;
use crate::models::valid_slug;
use crate::models::{Organization, User};

pub fn routes(route: &mut Router) {
    route.post("/api/ui/orgs", create);
    route.get("/api/ui/orgs/{org}", show);
    route.get("/api/ui/org-exists/{slug}", exists);
}

/// Organizations someone may create in a day.
pub const DAILY_CREATE_LIMIT: i64 = 5;
/// An organization's name, in characters.
pub const MAX_NAME: usize = 100;

/// `Err(message)` when `user` may not create an organization named `name` now.
///
/// # Errors
/// On a database error.
pub async fn may_create(user: &User, name: &str) -> laravel::Result<Result<(), String>> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Ok(Err(format!("an organization's name is 1 to {MAX_NAME} characters")));
    }
    if user.staff {
        return Ok(Ok(()));
    }
    let user_id = user.id;
    let row = db::query!(
        "SELECT (SELECT count(*) FROM memberships WHERE user_id = {user_id} AND source = 'created' \
                   AND created_at > now() - interval '24 hours') AS today, \
                (created_at > now() - interval '24 hours') AS new_account \
         FROM users WHERE id = {user_id}"
    )
    .select_one()
    .await?
    .ok_or_else(|| laravel::abort(401))?;
    let today: i64 = row.try_get("today")?;
    // Their own organization, made at sign-up, doesn't count.
    let personal = i64::from(today > 0 && row.try_get::<bool>("new_account")?);
    if today - personal >= DAILY_CREATE_LIMIT {
        return Ok(Err(format!(
            "you've created {DAILY_CREATE_LIMIT} organizations in the last 24 hours, the limit; try again tomorrow, or \
             ask support@fleetlayer.ai for more"
        )));
    }
    Ok(Ok(()))
}

#[laravel::input]
#[validate(authenticated)]
pub struct CreateInput {
    #[validate(required, max_length(60))]
    slug: String,
    #[validate(required)]
    name: String,
}

/// `POST /api/ui/orgs`: a new organization with the person as its admin and billing owner.
pub async fn create(
    Authenticated(user): Authenticated<User>,
    Valid(p): Valid<CreateInput>,
) -> laravel::Result<Json<Value>> {
    let slug = create_org(&user, &p.slug, &p.name).await?;
    Ok(Json(json!({ "slug": slug })))
}

/// A new organization with `user` as its admin; returns its slug. Errors: 422 for a slug or name it refuses or over
/// the daily limit, 409 for a slug that's taken.
///
/// # Errors
/// Those, and database errors.
pub async fn create_org(user: &User, slug: &str, name: &str) -> laravel::Result<String> {
    let p = CreateInput { slug: slug.to_string(), name: name.to_string() };
    if !valid_slug(&p.slug) {
        return Err(laravel::abort_with(
            422,
            "slugs use lowercase letters, digits and dashes, and can't be a reserved word such as account or api",
        ));
    }
    if let Err(e) = may_create(user, &p.name).await? {
        return Err(laravel::abort_with(422, e));
    }
    let (slug, name, user_id) = (p.slug, p.name.trim().to_string(), user.id);
    let created = db::transaction(async |tx| {
        let org: Option<i64> = db::query!(
            tx,
            "INSERT INTO organizations (pid, slug, name, billing_owner_id, created_at, updated_at) \
             VALUES (gen_random_uuid(), {slug}, {name}, {user_id}, now(), now()) ON CONFLICT (slug) DO NOTHING RETURNING id"
        )
        .scalar()
        .await?;
        if let Some(org) = org {
            db::query!(
                tx,
                "INSERT INTO memberships (organization_id, user_id, role, source, created_at, updated_at) \
                 VALUES ({org}, {user_id}, 'admin', 'created', now(), now())"
            )
            .insert()
            .await?;
        }
        Ok(org)
    })
    .await?;
    if created.is_none() {
        return Err(laravel::abort_with(409, "that slug is taken"));
    }
    Ok(slug)
}

/// `GET /api/ui/org-exists/{slug}`: whether an organization has the slug, for the new-organization form.
pub async fn exists(Params(slug): Params<String>) -> laravel::Result<Json<Value>> {
    let found: Option<i64> = db::query!("SELECT id FROM organizations WHERE slug = {slug}").scalar().await?;
    Ok(Json(json!({ "exists": found.is_some() })))
}

/// `GET /api/ui/orgs/{org}`: the organization's page for a member: the last 50 charges, this month's usage, its
/// members (with its billing owner), its billing email for those who manage billing, and for admins its pending
/// invitations.
pub async fn show(
    Authenticated(user): Authenticated<User>,
    Params(org): Params<String>,
) -> laravel::Result<Json<Value>> {
    let (org_id, _, role) = super::invitations::org_role(&user, &org).await?;
    let org = Organization::find_or_fail(org_id).await?;
    let admin = role == Role::Admin;
    let billing = super::billing_owner::may_manage(user.id, Some(role), org_id).await?;
    let history: Vec<Value> = db::query!(
        "SELECT -amount AS credits, kind, reference, \
           to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at FROM credit_transactions \
         WHERE organization_id = {org_id} AND kind = 'usage' ORDER BY id DESC LIMIT 50"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        Ok(json!({
            "credits": r.try_get::<i64>("credits")?, "kind": r.try_get::<String>("kind")?,
            "reference": r.try_get::<Option<String>>("reference")?,
            "created_at": r.try_get::<String>("created_at")?,
        }))
    })
    .collect::<laravel::Result<_>>()?;
    let invitations = if admin { super::invitations::pending(org_id).await? } else { Vec::new() };
    Ok(Json(json!({
        "slug": org.slug, "name": org.name, "role": role.as_str(),
        "usage": crate::domain::credits::usage(&org).await?,
        "subscribed": org.stripe_subscription_id.is_some(),
        "billing_email": if billing { org.billing_email.clone() } else { None },
        // Whether this person manages billing: an admin, or the billing owner
        "can_manage_billing": billing,
        "history": history,
        "members": super::invitations::members_json(org_id, admin).await?, "invitations": invitations,
    })))
}
