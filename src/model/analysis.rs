//! Statistics over a directory and everything below it.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::{RwLock, RwLockReadGuard};

use super::category::Category;
use super::tree::{Metric, NodeId, Tree, flag};

/// How many entries the rankings keep.
pub const TOP_COUNT: usize = 500;
/// Nodes visited between chances for the scanner to take the lock.
pub const YIELD_EVERY: usize = 32 * 1024;

#[derive(Clone, Copy, Default)]
pub struct Bucket {
    pub bytes: u64,
    pub files: u64,
}

impl Bucket {
    fn add(&mut self, bytes: u64) {
        self.bytes += bytes;
        self.files += 1;
    }
}

pub struct ExtensionStat {
    pub name: String,
    pub category: Category,
    pub bucket: Bucket,
}

/// Upper age limits in days, paired with labels. The last bucket is open.
pub const AGE_BANDS: [(u32, &str); 5] = [
    (30, "Past month"),
    (180, "1–6 months"),
    (365, "6–12 months"),
    (3 * 365, "1–3 years"),
    (u32::MAX, "Over 3 years"),
];

pub struct Analysis {
    pub total: Bucket,
    pub categories: [Bucket; Category::COUNT],
    /// Largest first.
    pub extensions: Vec<ExtensionStat>,
    pub ages: [Bucket; AGE_BANDS.len()],
    pub largest_files: Vec<NodeId>,
    pub largest_folders: Vec<NodeId>,
    /// Folders by the files directly inside them.
    pub heaviest_folders: Vec<(NodeId, u64)>,
    pub hidden: Bucket,
    pub cloud_only: Bucket,
    pub hard_links: Bucket,
}

#[derive(Clone, Copy, PartialEq)]
pub struct Scope {
    pub folder: NodeId,
    pub metric: Metric,
    /// Restricts the file ranking to one family.
    pub ranked_category: Option<Category>,
}

/// A bounded set of the largest items seen.
struct Top(BinaryHeap<Reverse<(u64, NodeId)>>);

impl Top {
    fn new() -> Self {
        Self(BinaryHeap::with_capacity(TOP_COUNT + 1))
    }

    fn offer(&mut self, size: u64, id: NodeId) {
        if size == 0 {
            return;
        }
        if self.0.len() < TOP_COUNT {
            self.0.push(Reverse((size, id)));
        } else if self.0.peek().is_some_and(|smallest| size > smallest.0.0) {
            self.0.pop();
            self.0.push(Reverse((size, id)));
        }
    }

    fn into_descending(self) -> Vec<(NodeId, u64)> {
        // Ascending order of `Reverse` is descending order of size.
        self.0.into_sorted_vec().into_iter().map(|Reverse((size, id))| (id, size)).collect()
    }
}

/// Returns `None` if cancelled. Safe to run while a scan is adding nodes.
pub fn analyze(lock: &RwLock<Tree>, scope: Scope, cancel: &AtomicBool) -> Option<Analysis> {
    let now = jiff::Timestamp::now().as_second().max(0) as u64;
    let metric = scope.metric;
    let mut by_extension: Vec<Bucket> = Vec::new();
    let mut ages = [Bucket::default(); AGE_BANDS.len()];
    let (mut total, mut hidden, mut cloud_only, mut hard_links) =
        (Bucket::default(), Bucket::default(), Bucket::default(), Bucket::default());
    let (mut files, mut folders, mut heaviest) = (Top::new(), Top::new(), Top::new());

    let mut tree = lock.read();
    let mut pending = vec![scope.folder];
    let mut since_yield = 0;
    while let Some(folder) = pending.pop() {
        let mut direct = 0;
        for id in tree.children(folder) {
            let node = *tree.node(id);
            let size = node.size(metric);
            if node.is_dir() {
                folders.offer(size, id);
                if node.files() > 0 || node.dirs > 0 {
                    pending.push(id);
                }
                continue;
            }
            direct += size;
            total.add(size);
            let extension = node.extension() as usize;
            if by_extension.len() <= extension {
                by_extension.resize(extension + 1, Bucket::default());
            }
            by_extension[extension].add(size);
            let age_days = (now.saturating_sub(u64::from(node.modified)) / 86_400) as u32;
            if let Some(band) = AGE_BANDS.iter().position(|&(limit, _)| age_days <= limit) {
                ages[band].add(size);
            }
            if node.has(flag::HIDDEN) {
                hidden.add(size);
            }
            if node.has(flag::CLOUD) {
                cloud_only.add(node.logical);
            }
            if node.has(flag::HARD_LINK) {
                hard_links.add(node.logical);
            }
            let ranked = scope.ranked_category.is_none_or(|c| c == tree.category(&node));
            if ranked {
                files.offer(size, id);
            }
        }
        heaviest.offer(direct, folder);

        since_yield += tree.children(folder).len() + 1;
        if since_yield >= YIELD_EVERY {
            since_yield = 0;
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            RwLockReadGuard::bump(&mut tree);
        }
    }

    let mut categories = [Bucket::default(); Category::COUNT];
    let mut extensions: Vec<ExtensionStat> = by_extension
        .into_iter()
        .enumerate()
        .filter(|(_, bucket)| bucket.files > 0)
        .map(|(id, bucket)| {
            let category = tree.extensions.category(id as u32);
            let slot = &mut categories[category as usize];
            slot.bytes += bucket.bytes;
            slot.files += bucket.files;
            ExtensionStat { name: tree.extensions.name(id as u32).to_owned(), category, bucket }
        })
        .collect();
    extensions.sort_unstable_by_key(|e| Reverse(e.bucket.bytes));

    let ids = |top: Top| top.into_descending().into_iter().map(|(id, _)| id).collect();
    Some(Analysis {
        total,
        categories,
        extensions,
        ages,
        largest_files: ids(files),
        largest_folders: ids(folders),
        heaviest_folders: heaviest.into_descending(),
        hidden,
        cloud_only,
        hard_links,
    })
}
