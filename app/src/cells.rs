//! Hosted planes' cells (sc-9504): the app asks the cell provisioner (sc-9505, `fleetlayer-cells provision`) for each
//! plane an organization asked for, and follows it until it runs. The provisioner, not the app, makes the cell's
//! namespace and secrets and picks its release; the app never touches the cluster.
//!
//! The contract, agreed with the cells side:
//!
//! - `POST /v1/cells` `{name, region, plane}`: 202 `{name, state}`. The same name and plane again gives the same
//!   answer; a different plane for a name in use is a 409.
//! - `GET /v1/cells/{name}`: `{name, state, address, release, updated_at}`, `state` being `creating`, `ready`,
//!   `failed`, `suspended` or `deleted`; 404 for a cell it doesn't know.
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

/// The signature's header.
pub const SIGNATURE_HEADER: &str = "Fleetlayer-Signature";

/// How long a plane may stay `requested` (the provisioner not yet asked, or refusing) before the heartbeat fails.
pub const REQUESTED_LIMIT_MINUTES: i64 = 10;

/// How long a cell may take to start before the heartbeat fails.
pub const CREATING_LIMIT_MINUTES: i64 = 30;

/// The states a plane's row can take from the provisioner's answer.
const STATES: &[&str] = &["creating", "ready", "failed", "suspended"];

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
}

impl Cell {
    /// The cell in the provisioner's answer about cell `name`, checked: the right name, a known state, and an address
    /// that's a bounded host and port.
    fn of(name: &str, body: &Value) -> laravel::Result<Self> {
        if body["name"].as_str() != Some(name) {
            return Err(laravel::Error::msg(format!("the provisioner answered about another cell than {name}")));
        }
        let state = body["state"].as_str().unwrap_or_default();
        if state != "deleted" && !STATES.contains(&state) {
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
        Ok(Self { state: state.to_string(), address: address.map(str::to_string) })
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
    let provisioner = match Provisioner::from_settings(config.section::<Cells>()) {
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
        "SELECT id, pid::text AS pid, name, region, state, address, \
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
        let minutes: i64 = row.try_get::<Option<i64>>("minutes")?.unwrap_or(0);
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
                Ok(None) => Err(laravel::Error::msg(format!("the provisioner has lost the cell (it was {state})"))),
                other => other,
            }
        };
        let cell = match cell {
            Ok(Some(cell)) => cell,
            Ok(None) => continue,
            Err(e) => {
                problems.push(format!("plane {name}: {e}"));
                if state == "requested" && minutes >= REQUESTED_LIMIT_MINUTES {
                    problems.push(format!("plane {name} has waited {minutes} minutes for its cell"));
                }
                continue;
            }
        };
        if cell.state == "deleted" {
            problems.push(format!("plane {name}: the provisioner says its cell is {}", cell.state));
            continue;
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
        }
        let minutes = if cell.state == state { minutes } else { 0 };
        if cell.state == "failed" {
            problems.push(format!("plane {name}'s cell failed"));
        } else if cell.state == "creating" && minutes >= CREATING_LIMIT_MINUTES {
            problems.push(format!("plane {name}'s cell has been starting for {minutes} minutes"));
        }
    }
    Ok(problems)
}
