//! Hosted planes' cells (sc-9504): the app asks the cell provisioner (sc-9505, `fleetlayer-cells provision`) for each
//! plane an organization asked for, and follows it until it runs. The provisioner, not the app, makes the cell's
//! namespace and secrets and picks its release; the app never touches the cluster.
//!
//! The contract, agreed with the cells side (each answer by example in `tests/provisioner-contract/`, copied from the
//! provisioner's repository by `scripts/refresh-provisioner-contract` and checked by `tests/provisioner_contract.rs`):
//!
//! - `POST /v1/cells` `{name, region, plane}`: 202 `{name, state}`. The same name and plane again gives the same
//!   answer; a different plane for a name in use is a 409.
//! - `GET /v1/cells/{name}`: `{name, state, address, release, updated_at, plane_id, waiting_for, plane_root,
//!   hooks_url, dashboard_url}`,
//!   `state` being `creating`, `ready`, `failed`, `suspended`, `deleted` or `purging`; 404 for a cell it doesn't know.
//!   `plane_id` is set once the owner's app has set the plane up, `waiting_for` is `"owner"` while the cell waits for
//!   that, and `plane_root` is true once the owner has made the plane's root. `hooks_url` and `dashboard_url` are the
//!   cell's public addresses (`https://…`) from hosted infra's hostnames, null until the cell runs or when none is
//!   published; the app records them and the plane card shows the webhook one (sc-9997).
//! - `POST /v1/cells`'s answer carries no setup code (since hosted cells' sc-10760; an older provisioner's one-off
//!   `setup_code` there is never read). The only code the app hands out is from `POST /v1/cells/{name}/setup-code`.
//! - `POST /v1/cells/{name}/suspend` and `/resume` `{reason}` (sc-10756): suspensions are kept per reason and the
//!   cell runs when none is left; both idempotent, answering the cell with `suspended_reasons` and `purge_at`
//!   ([`Provisioner::suspension`]). The app only ever uses the reason `unpaid` (`crate::billing::lapse`).
//! - `POST /v1/cells/{name}/setup-code` `{}`: 200 `{setup_code, expires_at}`, a new code replacing the one before,
//!   usable within about a minute and for 15 minutes; 409 once the plane has a root, 404 for an unknown cell
//!   ([`Provisioner::setup_code`]).
//! - Every request is signed with the app's Ed25519 key ([`Provisioner::signature`]), over the time, a nonce, the
//!   method, the host, the path and the body's SHA-256; the provisioner holds only the public keys, refuses a time more
//!   than 300 seconds off and a nonce it has seen inside that window.
//!
//! A name's cell, once asked for (`planes.sent_at`), stays the provisioner's for that plane: the name stays held even
//! if the plane is deleted, until the provisioner confirms the cell is gone. A cell the provisioner has lost while it
//! was starting is asked for again; one it lost after it ran is an alert, never made again, because a new cell would
//! be a new, empty plane at the old address.
//!
//! [`sync`] runs every minute while `FLEETLAYER_CELLS_URL` is set, and its heartbeat (`FLEETLAYER_CELLS_HEARTBEAT_URL`)
//! fails when the provisioner can't be reached, refuses, reports a cell failed or deleted under a live plane, or a
//! plane waits too long ([`REQUESTED_LIMIT_MINUTES`], [`CREATING_LIMIT_MINUTES`]). Unset, nothing runs, and a plane
//! asked for stays `requested`.

use base64::Engine as _;
use ed25519_dalek::{Signer as _, SigningKey};
use laravel::db;
use laravel::http::client;
use laravel::schedule::{self, Schedule};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};

use crate::config::Cells;
use crate::heartbeat;
use crate::notify::{self, Kind, To};

/// The signature's header.
pub const SIGNATURE_HEADER: &str = "Fleetlayer-Signature";

/// How long a plane may stay `requested` (the provisioner not yet asked, or refusing) before the heartbeat fails.
pub const REQUESTED_LIMIT_MINUTES: i64 = 10;

/// How long a cell may take to start before the heartbeat fails.
pub const CREATING_LIMIT_MINUTES: i64 = 30;

/// The states a plane's row can take from the provisioner's answer.
const STATES: &[&str] = &["creating", "ready", "failed", "suspended"];

/// The states of a cell that's going: deleted, or past that, being purged (hosted cells' sc-10772). Neither is a
/// plane row's state: under a live plane, each is a problem for the heartbeat.
const GOING: &[&str] = &["deleted", "purging"];

/// The longest cell address the app records.
const MAX_ADDRESS: usize = 255;

/// The most of one problem, and of all of them, that goes to the heartbeat (in its URL).
const MAX_PROBLEM: usize = 200;
const MAX_PROBLEMS: usize = 2_000;

/// The provisioner, as the settings name it.
pub struct Provisioner {
    url: String,
    /// The Host header the requests go with (`host[:port]`), which is signed.
    host: String,
    key_id: String,
    key: SigningKey,
}

/// A cell, as the provisioner reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cell {
    pub state: String,
    pub address: Option<String>,
    /// The plane's ID, once its owner's app has set it up.
    pub plane_id: Option<String>,
    /// The cell runs and waits for its owner's app.
    pub waiting_for_owner: bool,
    /// The owner has made the plane's root.
    pub has_root: bool,
    /// Where services send the plane's webhooks, publicly (`https://…`).
    pub hooks_url: Option<String>,
    /// The cell's view-only dashboard, publicly (`https://…`).
    pub dashboard_url: Option<String>,
}

/// A cell's suspensions, as the provisioner answered a suspend or resume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suspension {
    /// Why it's suspended, sorted; empty when it runs.
    pub reasons: Vec<String>,
    /// When the provisioner may delete its data (RFC 3339), while it's suspended.
    pub purge_at: Option<String>,
}

/// What the provisioner said to a request for a new setup code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupCode {
    /// The new code, which the cell takes within about a minute.
    New(String),
    /// The plane is set up: a new code would make nothing (409).
    SetUp,
    /// The provisioner doesn't know the cell (404).
    Unknown,
}

/// A public address as the provisioner reports them: `https://`, a lowercase host (and port), and an optional path of
/// plain characters, at most [`MAX_ADDRESS`] long. Nothing that could be markup or another scheme.
fn is_public_url(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("https://") else { return false };
    let (host, path) = rest.split_once('/').map_or((rest, ""), |(h, p)| (h, p));
    s.len() <= MAX_ADDRESS
        && !host.is_empty()
        && !host.starts_with(['.', '-', ':'])
        && host.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-.:".contains(&b))
        && path.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~/".contains(&b))
}

/// A plane ID as the plane makes them: `fk_` (a plane its owner's app set up, which every hosted one is: the kit mode
/// is bound into the ID, fleetlayer sc-10929) or `fp_` (set up by hand), then 26 base32 letters.
fn is_plane_id(s: &str) -> bool {
    s.len() == 29
        && (s.starts_with("fk_") || s.starts_with("fp_"))
        && s[3..].bytes().all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b))
}

/// A setup code as the provisioner makes them: `frs_h_` (hosted, sc-10901) or, before that, `frs_`, then 32 base32
/// letters (20 bytes).
fn is_setup_code(s: &str) -> bool {
    let rest = s.strip_prefix("frs_h_").or_else(|| s.strip_prefix("frs_")).unwrap_or_default();
    rest.len() == 32 && rest.bytes().all(|b| b.is_ascii_lowercase() || (b'2'..=b'7').contains(&b))
}

impl Cell {
    /// The cell in the provisioner's answer about cell `name`, checked: the right name, a known state, and an address
    /// that's a bounded host and port.
    fn of(name: &str, body: &Value) -> laravel::Result<Self> {
        if body["name"].as_str() != Some(name) {
            return Err(laravel::Error::msg(format!("the provisioner answered about another cell than {name}")));
        }
        let state = body["state"].as_str().unwrap_or_default();
        if !GOING.contains(&state) && !STATES.contains(&state) {
            return Err(laravel::Error::msg(format!("the provisioner gave cell {name} an unknown state")));
        }
        let address = body["address"].as_str();
        let valid = |a: &str| {
            !a.is_empty()
                && a.len() <= MAX_ADDRESS
                && a.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-.:".contains(&b))
        };
        if address.is_some_and(|a| !valid(a)) {
            return Err(laravel::Error::msg(format!("the provisioner gave cell {name} an address that isn't one")));
        }
        let plane_id = match &body["plane_id"] {
            Value::Null => None,
            Value::String(id) if is_plane_id(id) => Some(id.clone()),
            _ => {
                return Err(laravel::Error::msg(format!("the provisioner gave cell {name} a plane ID that isn't one")));
            }
        };
        let url = |field: &str| match &body[field] {
            Value::Null => Ok(None),
            Value::String(u) if is_public_url(u) => Ok(Some(u.clone())),
            _ => Err(laravel::Error::msg(format!(
                "the provisioner gave cell {name} a {field} that isn't an https address"
            ))),
        };
        let (hooks_url, dashboard_url) = (url("hooks_url")?, url("dashboard_url")?);
        Ok(Self {
            state: state.to_string(),
            address: address.map(str::to_string),
            plane_id,
            waiting_for_owner: body["waiting_for"].as_str() == Some("owner"),
            has_root: body["plane_root"].as_bool() == Some(true),
            hooks_url,
            dashboard_url,
        })
    }
}

impl Provisioner {
    /// The provisioner the settings name, or `None` without `FLEETLAYER_CELLS_URL`.
    ///
    /// # Errors
    /// When the URL is set without a key ID or a valid signing key.
    pub fn from_settings(cells: &Cells) -> laravel::Result<Option<Self>> {
        let set = |v: &Option<String>| v.as_deref().map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
        let Some(url) = set(&cells.url) else { return Ok(None) };
        let key_id = set(&cells.key_id)
            .ok_or_else(|| laravel::Error::msg("FLEETLAYER_CELLS_URL is set without FLEETLAYER_CELLS_KEY_ID"))?;
        let seed = set(&cells.signing_key)
            .ok_or_else(|| laravel::Error::msg("FLEETLAYER_CELLS_URL is set without FLEETLAYER_CELLS_SIGNING_KEY"))?;
        let seed: [u8; 32] = base64::engine::general_purpose::STANDARD
            .decode(seed)
            .ok()
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or_else(|| {
                laravel::Error::msg("FLEETLAYER_CELLS_SIGNING_KEY isn't a 32-byte Ed25519 seed in base64")
            })?;
        let parsed = url::Url::parse(&url)
            .ok()
            .filter(|u| u.host_str().is_some())
            .ok_or_else(|| laravel::Error::msg("FLEETLAYER_CELLS_URL isn't an address"))?;
        let host = match parsed.port() {
            Some(port) => format!("{}:{port}", parsed.host_str().unwrap_or_default()),
            None => parsed.host_str().unwrap_or_default().to_string(),
        }
        .to_lowercase();
        Ok(Some(Self { url: url.trim_end_matches('/').to_string(), host, key_id, key: SigningKey::from_bytes(&seed) }))
    }

    /// The `Fleetlayer-Signature` header for a request: `keyid=…,t=…,n=…,sig=…`, the signature (base64url, unpadded)
    /// over `t`, the nonce `n`, the method, the host, the path and the body's SHA-256 in hex, one per line.
    #[must_use]
    pub fn signature(&self, t: i64, nonce: &str, method: &str, path: &str, body: &[u8]) -> String {
        let message = format!("{t}\n{nonce}\n{method}\n{}\n{path}\n{}", self.host, hex::encode(Sha256::digest(body)));
        let sig = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(self.key.sign(message.as_bytes()).to_bytes());
        format!("keyid={},t={t},n={nonce},sig={sig}", self.key_id)
    }

    async fn send(&self, method: &str, path: &str, body: Option<&Value>) -> laravel::Result<(u16, Value)> {
        let bytes = body.map(|b| serde_json::to_vec(b).unwrap_or_default()).unwrap_or_default();
        self.send_bytes(method, path, bytes).await
    }

    /// [`Self::send`] with the body as the exact bytes to send (empty for none), for a caller that records their hash.
    pub(crate) async fn send_bytes(&self, method: &str, path: &str, bytes: Vec<u8>) -> laravel::Result<(u16, Value)> {
        let t = laravel::now().timestamp().as_second();
        // 22 letters and digits: about 130 bits, so each request's signature is its own even in the same second
        let nonce = laravel::str::random(22);
        let signature = self.signature(t, &nonce, method, path, &bytes);
        let url = format!("{}{path}", self.url);
        let pending = match method {
            "POST" => client::post(url).body(bytes, "application/json"),
            _ => client::get(url),
        };
        let response = pending.accept_json().header(SIGNATURE_HEADER, signature).await?;
        Ok((response.status().as_u16(), response.json().unwrap_or_default()))
    }

    /// Ask for plane `plane`'s cell, `name` in `region`.
    ///
    /// # Errors
    /// When the provisioner can't be reached or refuses.
    pub async fn create(&self, name: &str, region: &str, plane: &str) -> laravel::Result<Cell> {
        let (status, body) =
            self.send("POST", "/v1/cells", Some(&json!({ "name": name, "region": region, "plane": plane }))).await?;
        if !(200..300).contains(&status) {
            return Err(laravel::Error::msg(format!("the provisioner refused cell {name}: HTTP {status}: {body}")));
        }
        Cell::of(name, &body)
    }

    /// A new setup code for cell `name`, replacing the one before. Never logged or stored: the caller shows it once.
    ///
    /// # Errors
    /// When the provisioner can't be reached, answers with another error, or with something that isn't a setup code.
    pub async fn setup_code(&self, name: &str) -> laravel::Result<SetupCode> {
        let (status, body) = self.send("POST", &format!("/v1/cells/{name}/setup-code"), Some(&json!({}))).await?;
        match status {
            404 => Ok(SetupCode::Unknown),
            409 => Ok(SetupCode::SetUp),
            200..300 => match body["setup_code"].as_str() {
                Some(code) if is_setup_code(code) => Ok(SetupCode::New(code.to_string())),
                _ => Err(laravel::Error::msg(format!("the provisioner's new setup code for cell {name} isn't one"))),
            },
            // Only the status: an error's body carries no code under the contract, but this is a secret's path
            _ => {
                Err(laravel::Error::msg(format!("the provisioner refused a setup code for cell {name}: HTTP {status}")))
            }
        }
    }

    /// Suspend cell `name` for `reason` (`unpaid`), or lift that suspension (`resume`): the cell runs again once no
    /// reason is left. Idempotent. Returns its `purge_at` (RFC 3339) when it has one, or `None` for a cell the
    /// provisioner doesn't know (404).
    ///
    /// # Errors
    /// When the provisioner can't be reached or answers with another error (409 once it's purging).
    pub async fn suspension(&self, name: &str, suspend: bool, reason: &str) -> laravel::Result<Option<Suspension>> {
        let verb = if suspend { "suspend" } else { "resume" };
        let (status, body) =
            self.send("POST", &format!("/v1/cells/{name}/{verb}"), Some(&json!({ "reason": reason }))).await?;
        match status {
            404 => Ok(None),
            200..300 => Ok(Some(Suspension {
                reasons: body["suspended_reasons"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|r| r.as_str().map(str::to_string)).collect())
                    .unwrap_or_default(),
                purge_at: body["purge_at"].as_str().map(str::to_string),
            })),
            _ => Err(laravel::Error::msg(format!("the provisioner refused to {verb} cell {name}: HTTP {status}"))),
        }
    }

    /// Cell `name`, or `None` when the provisioner doesn't know it.
    ///
    /// # Errors
    /// When the provisioner can't be reached or answers with an error.
    pub async fn status(&self, name: &str) -> laravel::Result<Option<Cell>> {
        let (status, body) = self.send("GET", &format!("/v1/cells/{name}"), None).await?;
        match status {
            404 => Ok(None),
            200..300 => Cell::of(name, &body).map(Some),
            _ => Err(laravel::Error::msg(format!("the provisioner's answer for cell {name}: HTTP {status}: {body}"))),
        }
    }
}

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    // A run killed midway (a deploy) frees the lock after ten minutes, not the default day
    schedule
        .call(sync_with_heartbeat)
        .name("cells-sync")
        .every_minute()
        .without_overlapping_for(laravel::time::SignedDuration::from_secs(600))
        .on_one_runner();
}

async fn sync_with_heartbeat() -> laravel::Result<()> {
    let config = laravel::config();
    let provisioner = match Provisioner::from_settings(&config.section::<crate::config::Config>().cells) {
        Ok(Some(provisioner)) => provisioner,
        Ok(None) => return Ok(()),
        Err(e) => {
            // Settings that can't work: say so on the heartbeat, not only by its silence
            tracing::error!(error = %e, "cells sync");
            heartbeat::push(heartbeat::Heartbeat::Cells, Err(e.to_string())).await;
            return Err(e);
        }
    };
    let outcome = sync(&provisioner).await;
    let result = match &outcome {
        Ok(problems) if problems.is_empty() => Ok(()),
        Ok(problems) => Err(summary(problems)),
        Err(e) => Err(e.to_string()),
    };
    if let Err(e) = &result {
        tracing::error!(error = %e, "cells sync");
    }
    heartbeat::push(heartbeat::Heartbeat::Cells, result).await;
    outcome.map(|_| ())
}

/// The problems in a line short enough for the heartbeat's URL.
#[must_use]
pub fn summary(problems: &[String]) -> String {
    let cut = |s: &str, max: usize| match s.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    };
    let all = problems.iter().map(|p| cut(p, MAX_PROBLEM)).collect::<Vec<_>>().join("; ");
    cut(&all, MAX_PROBLEMS)
}

/// One pass: each plane that isn't deleted is asked for (`requested`) or followed (anything else), and its state and
/// address updated. Returns what's wrong, for the heartbeat; a plane's problem doesn't stop the others.
///
/// # Errors
/// On a database error.
pub async fn sync(provisioner: &Provisioner) -> laravel::Result<Vec<String>> {
    let rows = db::query!(
        "SELECT id, pid::text AS pid, organization_id, name, region, state, address, plane_id, waiting_for_owner, \
           has_root, hooks_url, dashboard_url, problem, \
           extract(epoch FROM now() - updated_at)::bigint / 60 AS minutes \
         FROM planes WHERE deleted_at IS NULL ORDER BY id"
    )
    .select()
    .await?;
    let mut problems = Vec::new();
    for row in &rows {
        let (id, pid, name, region): (i64, String, String, String) =
            (row.try_get("id")?, row.try_get("pid")?, row.try_get("name")?, row.try_get("region")?);
        let (state, address): (String, Option<String>) = (row.try_get("state")?, row.try_get("address")?);
        let setup: (Option<String>, bool, bool) =
            (row.try_get("plane_id")?, row.try_get("waiting_for_owner")?, row.try_get("has_root")?);
        let urls: (Option<String>, Option<String>) = (row.try_get("hooks_url")?, row.try_get("dashboard_url")?);
        let minutes: i64 = row.try_get::<Option<i64>>("minutes")?.unwrap_or(0);
        let recorded: Option<String> = row.try_get("problem")?;
        let cell = if state == "requested" {
            // Recorded before the request goes, so the name stays held whatever happens to the answer; a plane
            // deleted or released meanwhile isn't asked for
            let marked: Option<i64> = db::query!(
                "UPDATE planes SET sent_at = COALESCE(sent_at, now()) WHERE id = {id} AND deleted_at IS NULL RETURNING id"
            )
            .scalar()
            .await?;
            if marked.is_none() {
                continue;
            }
            provisioner.create(&name, &region, &pid).await.map(Some)
        } else {
            match provisioner.status(&name).await {
                // Lost while it started: ask again, which is safe for the same plane
                Ok(None) if state == "creating" => provisioner.create(&name, &region, &pid).await.map(Some),
                // Lost after it ran: a new cell would be a new, empty plane, so a person decides
                Ok(None) => Err(laravel::Error::msg(format!("{LOST} (it was {state})"))),
                other => other,
            }
        };
        let cell = match cell {
            Ok(Some(cell)) => cell,
            Ok(None) => continue,
            Err(e) => {
                let lost = e.to_string().contains(LOST);
                problems.push(format!("plane {name}: {e}"));
                let slow = state == "requested" && minutes >= REQUESTED_LIMIT_MINUTES;
                if slow {
                    problems.push(format!("plane {name} has waited {minutes} minutes for its cell"));
                }
                // An unreachable provisioner says nothing new about the plane: what was recorded stays
                if lost || slow {
                    record_problem(id, recorded.as_deref(), Some(if lost { "lost" } else { "slow" })).await?;
                }
                continue;
            }
        };
        if GOING.contains(&cell.state.as_str()) {
            problems.push(format!("plane {name}: the provisioner says its cell is {}", cell.state));
            continue;
        }
        let cell_setup = (cell.plane_id.clone(), cell.waiting_for_owner, cell.has_root);
        if cell_setup != setup {
            let (plane_id, waiting, root) = cell_setup;
            // A plane's ID, once set, is never replaced: a different one would be another plane at the same address
            let changed_id = setup.0.as_ref().is_some_and(|old| plane_id.as_ref() != Some(old));
            if changed_id {
                problems.push(format!("plane {name}: the provisioner reports another plane ID than the one recorded"));
            } else {
                db::query!(
                    "UPDATE planes SET plane_id = {plane_id}, waiting_for_owner = {waiting}, has_root = {root} \
                     WHERE id = {id}"
                )
                .update()
                .await?;
            }
        }
        if (&cell.hooks_url, &cell.dashboard_url) != (&urls.0, &urls.1) {
            let (hooks, dashboard) = (cell.hooks_url.as_deref(), cell.dashboard_url.as_deref());
            db::query!("UPDATE planes SET hooks_url = {hooks}, dashboard_url = {dashboard} WHERE id = {id}")
                .update()
                .await?;
        }
        if cell.state != state || cell.address != address {
            let (new_state, new_address) = (cell.state.as_str(), cell.address.as_deref());
            // updated_at marks the last change of state, which the time limits count from
            db::query!(
                "UPDATE planes SET state = {new_state}, address = {new_address}, \
                   updated_at = CASE WHEN state = {new_state} THEN updated_at ELSE now() END \
                 WHERE id = {id}"
            )
            .update()
            .await?;
            tracing::info!(plane = %pid, name, from = state, to = new_state, "plane's cell changed");
            if cell.state == "failed" {
                // Its admins hear once per failure; the heartbeat below alerts the team
                let kind = Kind::PlaneFailed { address: format!("{name}.{}", crate::planes::DOMAIN) };
                let key = format!("plane_failed:{id}:{}", laravel::now().timestamp().as_second());
                notify::queue(&kind, To::Admins(row.try_get("organization_id")?), None, &key).await?;
            }
        }
        let minutes = if cell.state == state { minutes } else { 0 };
        let slow = cell.state == "creating" && minutes >= CREATING_LIMIT_MINUTES;
        if cell.state == "failed" {
            problems.push(format!("plane {name}'s cell failed"));
        } else if slow {
            problems.push(format!("plane {name}'s cell has been starting for {minutes} minutes"));
        }
        record_problem(id, recorded.as_deref(), slow.then_some("slow")).await?;
    }
    Ok(problems)
}

/// How a lost cell's problem starts: the plane ran, and the provisioner no longer has its cell.
const LOST: &str = "the provisioner has lost the cell";

/// Record plane `id`'s problem for its card, when it changed from `recorded`.
async fn record_problem(id: i64, recorded: Option<&str>, problem: Option<&str>) -> laravel::Result<()> {
    if recorded != problem {
        db::query!("UPDATE planes SET problem = {problem} WHERE id = {id}").update().await?;
    }
    Ok(())
}
