//! Metered usage and the monthly spending cap (sc-9503): a charge is recorded once, refused past the cap or once the
//! organization has lapsed, and the cap is set by admins and the billing owner only.

use app::billing::usage::{Charged, Refused, charge, spent_this_month};
use app::models::User;
use laravel::db;
use laravel::model::create;
use laravel::testing::prelude::*;

async fn org() -> laravel::Result<i64> {
    Ok(db::query!(
        "INSERT INTO organizations (pid, slug, name, created_at, updated_at) \
         VALUES (gen_random_uuid(), 'acme', 'Acme', now(), now()) RETURNING id"
    )
    .scalar()
    .await?
    .expect("an id"))
}

async fn member(org: i64, email: &str, role: &str) -> laravel::Result<User> {
    let user = create!(User { pid: laravel::str::uuid7(), name: "Someone", email: email, staff: false }).await?;
    let id = user.id;
    db::query!(
        "INSERT INTO memberships (organization_id, user_id, role, source, created_at, updated_at) \
         VALUES ({org}, {id}, {role}, 'created', now(), now())"
    )
    .insert()
    .await?;
    Ok(user)
}

#[laravel::test]
async fn charges_stop_at_the_cap_and_count_once(app: Application) -> laravel::Result<()> {
    let org = org().await?;
    // No cap: anything goes, once per reference
    assert_eq!(charge(org, "machine_hours", 2.0, 300, "m1:h1").await?, Ok(Charged::Recorded));
    assert_eq!(charge(org, "machine_hours", 2.0, 300, "m1:h1").await?, Ok(Charged::Already));
    assert_eq!(spent_this_month(org).await?, 300);

    db::query!("UPDATE organizations SET monthly_cap_cents = 1000 WHERE id = {org}").update().await?;
    assert_eq!(charge(org, "machine_hours", 4.0, 700, "m1:h2").await?, Ok(Charged::Recorded), "exactly the cap");
    assert_eq!(
        charge(org, "machine_hours", 1.0, 1, "m1:h3").await?,
        Err(Refused::OverCap { cap_cents: 1000, spent_cents: 1000 })
    );
    let message = Refused::OverCap { cap_cents: 1000, spent_cents: 1000 }.to_string();
    assert!(message.contains("$10.00 of $10.00"), "{message}");
    // Last month's usage doesn't count
    db::query!("UPDATE usage_charges SET created_at = date_trunc('month', now()) - interval '1 day'").update().await?;
    assert_eq!(spent_this_month(org).await?, 0);
    assert_eq!(charge(org, "machine_hours", 1.0, 100, "m1:h3").await?, Ok(Charged::Recorded));

    // Lapsed: nothing new
    db::query!("UPDATE organizations SET trial_ends_at = now() - interval '1 day' WHERE id = {org}").update().await?;
    assert_eq!(charge(org, "machine_hours", 1.0, 100, "m1:h4").await?, Err(Refused::Lapsed));
    assert!(charge(org, "machine_hours", -1.0, 100, "m1:h5").await.is_err(), "never negative");
    let _ = app;
    Ok(())
}

#[laravel::test]
async fn admins_and_the_billing_owner_set_the_cap(app: Application) -> laravel::Result<()> {
    let org = org().await?;
    let admin = member(org, "admin@example.com", "admin").await?;
    let owner = member(org, "owner@example.com", "read").await?;
    let other = member(org, "other@example.com", "member").await?;
    let owner_id = owner.id;
    db::query!("UPDATE organizations SET billing_owner_id = {owner_id} WHERE id = {org}").update().await?;
    let set = |user: &User, cap: serde_json::Value| {
        app.put("/api/ui/orgs/acme/billing/cap")
            .acting_as(user)
            .header("sec-fetch-site", "same-origin")
            .json(json!({ "cap_cents": cap }))
    };
    set(&other, json!(5000)).await.assert_status(403);
    set(&owner, json!(-1)).await.assert_status(400);
    set(&owner, json!(10_000_001)).await.assert_status(400);
    set(&owner, json!(5000)).await.assert_ok().assert_json_path("cap_cents", 5000);
    app.get("/api/ui/orgs/acme")
        .acting_as(&owner)
        .await
        .assert_ok()
        .assert_json_path("billing.monthly_cap_cents", 5000)
        .assert_json_path("spending.this_month_cents", 0);
    assert!(app.get("/api/ui/orgs/acme").acting_as(&other).await.json()["spending"].is_null());
    set(&admin, json!(null)).await.assert_ok().assert_json_path("cap_cents", json!(null));
    Ok(())
}
