//! What changed between two scans of the same locations.

use std::cmp::Reverse;
use std::sync::atomic::{AtomicBool, Ordering};

use rustc_hash::FxHashMap;

use super::tree::{Metric, NodeId, ROOT, Tree, flag};

/// Changes below this size are summed per folder instead of listed.
const NOTABLE: u64 = 1024 * 1024;
const REPORT_LIMIT: usize = 500;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Removed,
    Resized,
    /// Many small changes directly inside one folder.
    Scattered,
}

pub struct Change {
    pub kind: ChangeKind,
    pub path: String,
    pub is_dir: bool,
    pub before: u64,
    pub after: u64,
    /// The item in the newer tree, unless it was removed.
    pub node: Option<NodeId>,
}

impl Change {
    pub fn delta(&self) -> i64 {
        self.after as i64 - self.before as i64
    }
}

#[derive(Default)]
pub struct DiffReport {
    /// Largest absolute change first.
    pub changes: Vec<Change>,
    pub gained: u64,
    pub freed: u64,
    /// Locations present in both scans.
    pub compared: Vec<String>,
}

struct Found {
    kind: ChangeKind,
    old: Option<NodeId>,
    new: Option<NodeId>,
    before: u64,
    after: u64,
}

/// Returns `None` if cancelled.
pub fn compare(
    old: &Tree,
    new: &Tree,
    metric: Metric,
    cancel: &AtomicBool,
) -> Option<DiffReport> {
    let mut report = DiffReport::default();
    let mut found: Vec<Found> = Vec::new();
    let mut pending: Vec<(NodeId, NodeId)> = Vec::new();

    for new_location in new.children(ROOT) {
        let name = new.name(new_location);
        let old_location =
            old.children(ROOT).find(|&id| old.name(id).eq_ignore_ascii_case(name));
        if let Some(old_location) = old_location {
            report.compared.push(name.to_owned());
            pending.push((old_location, new_location));
        }
    }

    let mut old_by_name: FxHashMap<&str, NodeId> = FxHashMap::default();
    while let Some((old_dir, new_dir)) = pending.pop() {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        // A folder that only one scan could read would look created or deleted.
        if old.node(old_dir).has(flag::DENIED) || new.node(new_dir).has(flag::DENIED) {
            continue;
        }
        old_by_name.clear();
        old_by_name.extend(old.children(old_dir).map(|id| (old.name(id), id)));
        let (mut small_before, mut small_after) = (0u64, 0u64);

        let mut record = |kind, old_id: Option<NodeId>, new_id: Option<NodeId>| {
            let before = old_id.map_or(0, |id| old.node(id).size(metric));
            let after = new_id.map_or(0, |id| new.node(id).size(metric));
            if before.abs_diff(after) >= NOTABLE {
                found.push(Found { kind, old: old_id, new: new_id, before, after });
            } else {
                small_before += before;
                small_after += after;
            }
        };
        for new_id in new.children(new_dir) {
            match old_by_name.remove(new.name(new_id)) {
                Some(old_id) => {
                    let both_dirs = old.node(old_id).is_dir() && new.node(new_id).is_dir();
                    if both_dirs {
                        pending.push((old_id, new_id));
                    } else {
                        record(ChangeKind::Resized, Some(old_id), Some(new_id));
                    }
                }
                None => record(ChangeKind::Added, None, Some(new_id)),
            }
        }
        for &old_id in old_by_name.values() {
            record(ChangeKind::Removed, Some(old_id), None);
        }
        if small_before.abs_diff(small_after) >= NOTABLE {
            found.push(Found {
                kind: ChangeKind::Scattered,
                old: Some(old_dir),
                new: Some(new_dir),
                before: small_before,
                after: small_after,
            });
        } else {
            report.gained += small_after.saturating_sub(small_before);
            report.freed += small_before.saturating_sub(small_after);
        }
    }

    for change in &found {
        report.gained += change.after.saturating_sub(change.before);
        report.freed += change.before.saturating_sub(change.after);
    }
    found.sort_unstable_by_key(|c| Reverse(c.before.abs_diff(c.after)));
    found.truncate(REPORT_LIMIT);
    report.changes = found
        .into_iter()
        .filter_map(|change| {
            let (tree, id) = match (change.new, change.old) {
                (Some(id), _) => (new, id),
                (None, Some(id)) => (old, id),
                (None, None) => return None,
            };
            Some(Change {
                kind: change.kind,
                path: tree.path(id),
                is_dir: tree.node(id).is_dir(),
                before: change.before,
                after: change.after,
                node: change.new,
            })
        })
        .collect();
    Some(report)
}
