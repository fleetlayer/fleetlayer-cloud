//! A lapsed organization's hosted plane (sc-10756, Nathan's decision): an organization whose trial ended with no
//! plan, whose subscription ended, or whose payment kept failing (`crate::billing::standing` says lapsed) keeps its
//! plane for a while, then loses it.
//!
//! 1. Its admins hear at once that the plane stops in [`SUSPEND_DAYS`] days unless it chooses a plan
//!    (`organizations.lapsed_at` records when this job first saw it lapsed).
//! 2. [`SUSPEND_DAYS`] later the plane's cell is suspended for `unpaid` (`POST /v1/cells/{name}/suspend`), and they
//!    hear when its data is deleted: the provisioner's `purge_at`, 30 days after the suspension.
//! 3. [`WARN_DAYS`] before `purge_at` they hear again.
//! 4. Paying (good standing again) lifts the `unpaid` suspension (`/resume`) and starts over.
//!
//! Deleting the data at `purge_at` is the provisioner's `DELETE` (sc-10772): until it exists, a suspended plane stays
//! suspended. Only while the plans can be bought (`Stripe::can_sell`), as with the trial's emails: nobody loses a
//! plane they had no way to pay for. The hourly run's heartbeat (`FLEETLAYER_PLANE_LAPSES_HEARTBEAT_URL`) fails when
//! a step that's due didn't happen.

use laravel::db;
use laravel::schedule::{self, Schedule};
use laravel::time::{SignedDuration, Timestamp};

use super::{Standing, standing};
use crate::cells::Provisioner;
use crate::heartbeat;
use crate::models::Organization;
use crate::notify::{self, Kind, To};

/// Days from the lapse to the plane's suspension.
pub const SUSPEND_DAYS: i64 = 7;

/// Days before the data's deletion that the admins hear again.
pub const WARN_DAYS: i64 = 7;

/// The provisioner's suspension reason for an organization that hasn't paid; the only one the app sets or lifts.
pub const REASON: &str = "unpaid";

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    schedule.call(scheduled).name("plane-lapses").hourly().without_overlapping().on_one_runner();
}

/// The scheduled run and its heartbeat. Lapses are acted on only while the plans can be bought; resuming a plane
/// whose organization is in good standing again happens either way.
///
/// # Errors
/// On a database error.
pub async fn scheduled() -> laravel::Result<()> {
    let config = laravel::config();
    let settings = config.section::<crate::config::Config>();
    let provisioner = Provisioner::from_settings(&settings.cells).ok().flatten();
    let outcome = run(provisioner.as_ref(), settings.stripe.can_sell()).await;
    let health = match &outcome {
        Ok(problems) if problems.is_empty() => Ok(()),
        Ok(problems) => Err(problems.join("; ")),
        Err(e) => Err(e.to_string()),
    };
    if let Err(e) = &health {
        tracing::error!(error = %e, "plane lapses");
    }
    heartbeat::push(heartbeat::Heartbeat::PlaneLapses, health).await;
    outcome.map(|_| ())
}

fn days(n: i64) -> SignedDuration {
    SignedDuration::from_hours(24 * n)
}

fn date(t: Timestamp) -> String {
    t.strftime("%-d %B %Y").to_string()
}

/// A plane sent to the provisioner.
struct Plane {
    id: i64,
    name: String,
    api_url: Option<String>,
    suspended_at: Option<Timestamp>,
    purge_at: Option<Timestamp>,
}

impl Plane {
    fn address(&self) -> String {
        crate::planes::address(&self.name, self.api_url.as_deref())
    }
}

/// One run over every organization with a plane sent to the provisioner, or a lapse recorded: lapsed ones only when
/// `sellable`, those in good standing always. Returns what went wrong: steps that were due and didn't happen.
///
/// # Errors
/// On a database error.
pub async fn run(provisioner: Option<&Provisioner>, sellable: bool) -> laravel::Result<Vec<String>> {
    let orgs: Vec<i64> = db::query!(
        "SELECT id FROM organizations WHERE lapsed_at IS NOT NULL OR id IN \
           (SELECT organization_id FROM planes WHERE deleted_at IS NULL AND sent_at IS NOT NULL) ORDER BY id"
    )
    .select_as()
    .await?;
    let mut problems = Vec::new();
    for org_id in orgs {
        let Some(org) = Organization::find(org_id).await? else { continue };
        let planes = planes_of(org_id).await?;
        if standing(&org, laravel::now().timestamp()) == Standing::Lapsed {
            if sellable {
                lapsed(&org, &planes, provisioner, &mut problems).await?;
            }
        } else {
            in_good_standing(&org, &planes, provisioner, &mut problems).await?;
        }
    }
    Ok(problems)
}

async fn planes_of(org_id: i64) -> laravel::Result<Vec<Plane>> {
    db::query!(
        "SELECT id, name, api_url, unpaid_suspended_at, purge_at FROM planes \
         WHERE organization_id = {org_id} AND deleted_at IS NULL AND sent_at IS NOT NULL ORDER BY id"
    )
    .select()
    .await?
    .iter()
    .map(|r| {
        Ok(Plane {
            id: r.try_get("id")?,
            name: r.try_get("name")?,
            api_url: r.try_get("api_url")?,
            suspended_at: r.try_get("unpaid_suspended_at")?,
            purge_at: r.try_get("purge_at")?,
        })
    })
    .collect()
}

/// Queue an email to the organization's admins once (by `key`), and say so when it isn't in the outbox afterwards.
async fn tell(org_id: i64, kind: &Kind, key: &str, problems: &mut Vec<String>) -> laravel::Result<()> {
    notify::queue(kind, To::Admins(org_id), None, key).await?;
    // Each recipient's row is `<key>:<recipient>`
    let prefix = format!("{key}:");
    let queued: Option<i64> =
        db::query!("SELECT id FROM emails WHERE starts_with(dedupe_key, {prefix}) LIMIT 1").scalar().await?;
    if queued.is_none() {
        problems.push(format!("organization {org_id}: {} not queued", kind.name()));
    }
    Ok(())
}

async fn lapsed(
    org: &Organization,
    planes: &[Plane],
    provisioner: Option<&Provisioner>,
    problems: &mut Vec<String>,
) -> laravel::Result<()> {
    if planes.is_empty() {
        return Ok(());
    }
    let org_id = org.id;
    let lapsed_at: Timestamp = match org.lapsed_at {
        Some(t) => t,
        None => db::query!("UPDATE organizations SET lapsed_at = now() WHERE id = {org_id} RETURNING lapsed_at")
            .scalar()
            .await?
            .ok_or_else(|| laravel::Error::msg("no lapsed_at"))?,
    };
    let now = laravel::now().timestamp();
    let suspend_on = lapsed_at + days(SUSPEND_DAYS);
    for plane in planes {
        let lapse = lapsed_at.as_second();
        let kind = Kind::PlaneLapsing { address: plane.address(), on: date(suspend_on) };
        tell(org_id, &kind, &format!("plane_lapsing:{}:{lapse}", plane.id), problems).await?;
        let purge_at = match (plane.suspended_at, plane.purge_at) {
            (Some(_), purge_at) => purge_at,
            (None, _) if now < suspend_on => continue,
            (None, _) => match suspend(plane, provisioner, problems).await? {
                Some(purge_at) => {
                    let kind = Kind::PlaneSuspended { address: plane.address(), deleted_on: purge_at.map(date) };
                    tell(org_id, &kind, &format!("plane_suspended:{}:{lapse}", plane.id), problems).await?;
                    purge_at
                }
                None => continue,
            },
        };
        if let Some(purge_at) = purge_at
            && now >= purge_at - days(WARN_DAYS)
        {
            let kind = Kind::PlaneDeletionSoon { address: plane.address(), deleted_on: date(purge_at) };
            let key = format!("plane_deletion_soon:{}:{}", plane.id, purge_at.as_second());
            tell(org_id, &kind, &key, problems).await?;
        }
    }
    Ok(())
}

/// Suspend the plane's cell for [`REASON`] and record it: `Some` with its `purge_at` (null until the provisioner
/// deletes, sc-10772), or `None` when it didn't happen (a problem). Any 2xx is recorded, whatever its body.
async fn suspend(
    plane: &Plane,
    provisioner: Option<&Provisioner>,
    problems: &mut Vec<String>,
) -> laravel::Result<Option<Option<Timestamp>>> {
    let Some(provisioner) = provisioner else {
        problems.push(format!("plane {}: due to be suspended, and the provisioner isn't configured", plane.name));
        return Ok(None);
    };
    let answer = match provisioner.suspension(&plane.name, true, REASON).await {
        Ok(Some(answer)) => answer,
        Ok(None) => {
            problems.push(format!("plane {}: the provisioner doesn't know its cell", plane.name));
            return Ok(None);
        }
        Err(e) => {
            problems.push(format!("plane {}: {e}", plane.name));
            return Ok(None);
        }
    };
    let purge_at = answer.purge_at.as_deref().and_then(|t| t.parse::<Timestamp>().ok());
    let (id, purge) = (plane.id, purge_at.map(|t| t.to_string()));
    db::query!("UPDATE planes SET unpaid_suspended_at = now(), purge_at = {purge}::timestamptz WHERE id = {id}")
        .update()
        .await?;
    tracing::info!(plane = plane.name, purge_at = purge, "suspended a lapsed organization's plane");
    Ok(Some(purge_at))
}

/// Paid up again: lift the `unpaid` suspension of every plane, when the organization lapsed or a plane is recorded
/// suspended (resuming is idempotent, so a suspension the app didn't get to record is lifted too), and forget the
/// lapse once every resume worked.
async fn in_good_standing(
    org: &Organization,
    planes: &[Plane],
    provisioner: Option<&Provisioner>,
    problems: &mut Vec<String>,
) -> laravel::Result<()> {
    if org.lapsed_at.is_none() && planes.iter().all(|p| p.suspended_at.is_none()) {
        return Ok(());
    }
    let mut all_resumed = true;
    for plane in planes {
        let resumed = match provisioner {
            None => Err("the provisioner isn't configured".to_string()),
            Some(p) => match p.suspension(&plane.name, false, REASON).await {
                Ok(Some(_)) => Ok(()),
                Ok(None) => Err("the provisioner doesn't know its cell".to_string()),
                Err(e) => Err(e.to_string()),
            },
        };
        match resumed {
            Ok(()) => {
                let id = plane.id;
                db::query!("UPDATE planes SET unpaid_suspended_at = NULL, purge_at = NULL WHERE id = {id}")
                    .update()
                    .await?;
                tracing::info!(plane = plane.name, "resumed a plane: its organization paid");
            }
            Err(e) => {
                all_resumed = false;
                problems.push(format!("plane {}: due to resume: {e}", plane.name));
            }
        }
    }
    if all_resumed && org.lapsed_at.is_some() {
        let org_id = org.id;
        db::query!("UPDATE organizations SET lapsed_at = NULL WHERE id = {org_id}").update().await?;
    }
    Ok(())
}
