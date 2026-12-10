//! How far a hosted plane's owner has set it up, as the cell provisioner reports it at each sync (`crate::cells`):
//! its ID, whether the cell waits for the owner, whether they made the plane's root, and whether they signed rules of
//! their own (sc-11257).

use laravel::db;

use crate::cells::Cell;

/// What the app recorded of a plane's setup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setup {
    pub plane_id: Option<String>,
    pub waiting_for_owner: bool,
    pub has_root: bool,
    pub own_policy: bool,
}

impl Setup {
    fn of(cell: &Cell) -> Self {
        Self {
            plane_id: cell.plane_id.clone(),
            waiting_for_owner: cell.waiting_for_owner,
            has_root: cell.has_root,
            own_policy: cell.own_policy,
        }
    }
}

/// Record what the provisioner says of plane `id`'s setup, when it changed from `kept`. A plane's ID, once set, is
/// never replaced: a different one would be another plane at the same address, so that's a problem instead.
///
/// # Errors
/// On a database error.
pub async fn record(id: i64, name: &str, kept: Setup, cell: &Cell, problems: &mut Vec<String>) -> laravel::Result<()> {
    let now = Setup::of(cell);
    if now == kept {
        return Ok(());
    }
    if kept.plane_id.as_ref().is_some_and(|old| now.plane_id.as_ref() != Some(old)) {
        problems.push(format!("plane {name}: the provisioner reports another plane ID than the one recorded"));
        return Ok(());
    }
    let Setup { plane_id, waiting_for_owner: waiting, has_root: root, own_policy: policy } = now;
    db::query!(
        "UPDATE planes SET plane_id = {plane_id}, waiting_for_owner = {waiting}, has_root = {root}, \
         own_policy = {policy} WHERE id = {id}"
    )
    .update()
    .await?;
    Ok(())
}
