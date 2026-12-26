//! Search across every scanned name, with a small query language:
//! `report ext:pdf >100mb`, `type:video`, `is:hidden`.

use std::cmp::Reverse;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::{RwLock, RwLockReadGuard};

use super::analysis::YIELD_EVERY;
use super::category::Category;
use super::tree::{Metric, Node, NodeId, Tree, flag};

pub const RESULT_LIMIT: usize = 5_000;

#[derive(Clone, PartialEq, Default, Debug)]
pub struct Query {
    words: Vec<String>,
    extensions: Vec<String>,
    category: Option<Category>,
    min_size: Option<u64>,
    max_size: Option<u64>,
    required_flags: u16,
    only_files: bool,
}

impl Query {
    pub fn parse(text: &str) -> Self {
        let mut query = Self::default();
        for token in text.split_whitespace() {
            let lower = token.to_lowercase();
            if let Some(extension) = lower.strip_prefix("ext:") {
                query.extensions.extend(
                    extension
                        .split(',')
                        .map(|e| e.trim_start_matches('.').to_owned())
                        .filter(|e| !e.is_empty()),
                );
            } else if let Some(category) =
                lower.strip_prefix("type:").and_then(Category::from_keyword)
            {
                query.category = Some(category);
            } else if let Some(size) = lower.strip_prefix('>').and_then(parse_size) {
                query.min_size = Some(size);
            } else if let Some(size) = lower.strip_prefix('<').and_then(parse_size) {
                query.max_size = Some(size);
            } else {
                match lower.as_str() {
                    "is:folder" | "is:dir" => query.required_flags |= flag::DIR,
                    "is:file" => query.only_files = true,
                    "is:hidden" => query.required_flags |= flag::HIDDEN,
                    "is:system" => query.required_flags |= flag::SYSTEM,
                    "is:cloud" => query.required_flags |= flag::CLOUD,
                    "is:link" => query.required_flags |= flag::LINK,
                    _ => query.words.push(lower),
                }
            }
        }
        query
    }

    pub fn folders_only(mut self) -> Self {
        self.required_flags |= flag::DIR;
        self
    }

    pub fn files_only(mut self) -> Self {
        self.only_files = true;
        self
    }

    pub fn of_category(mut self, category: Category) -> Self {
        self.category = Some(category);
        self
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn matches(&self, tree: &Tree, id: NodeId, node: &Node, metric: Metric) -> bool {
        let size = node.size(metric);
        let file_only = self.only_files || self.category.is_some() || !self.extensions.is_empty();
        if node.flags & self.required_flags != self.required_flags
            || (file_only && node.is_dir())
            || self.min_size.is_some_and(|min| size < min)
            || self.max_size.is_some_and(|max| size > max)
            || self.category.is_some_and(|c| c != tree.category(node))
        {
            return false;
        }
        if !self.extensions.is_empty() {
            let extension = tree.extensions.name(node.extension());
            if !self.extensions.iter().any(|e| e == extension) {
                return false;
            }
        }
        let name = tree.name(id);
        self.words.iter().all(|word| contains_ignoring_case(name, word))
    }
}

/// `needle` must be lowercase.
fn contains_ignoring_case(haystack: &str, needle: &str) -> bool {
    if !needle.is_ascii() {
        return haystack.to_lowercase().contains(needle);
    }
    let (haystack, needle) = (haystack.as_bytes(), needle.as_bytes());
    let Some(&first) = needle.first() else {
        return true;
    };
    memchr::memchr2_iter(first, first.to_ascii_uppercase(), haystack).any(|at| {
        haystack
            .get(at..at + needle.len())
            .is_some_and(|window| window.eq_ignore_ascii_case(needle))
    })
}

fn parse_size(text: &str) -> Option<u64> {
    let split = text.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let number: f64 = number.parse().ok()?;
    let scale: u64 = match unit {
        "" | "b" => 1,
        "k" | "kb" => 1 << 10,
        "m" | "mb" => 1 << 20,
        "g" | "gb" => 1 << 30,
        "t" | "tb" => 1 << 40,
        _ => return None,
    };
    Some((number * scale as f64) as u64)
}

#[derive(Default)]
pub struct SearchResult {
    /// Largest first, at most [`RESULT_LIMIT`].
    pub hits: Vec<NodeId>,
    pub total: usize,
}

/// Returns `None` if cancelled.
pub fn search(
    lock: &RwLock<Tree>,
    query: &Query,
    metric: Metric,
    cancel: &AtomicBool,
) -> Option<SearchResult> {
    let mut found: Vec<(u64, NodeId)> = Vec::new();
    let mut tree = lock.read();
    // Node 0 is the synthetic root.
    let mut next = 1;
    while next < tree.len() {
        let end = tree.len().min(next + YIELD_EVERY);
        for id in next as NodeId..end as NodeId {
            let node = tree.node(id);
            if query.matches(&tree, id, node, metric) {
                found.push((node.size(metric), id));
            }
        }
        next = end;
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        RwLockReadGuard::bump(&mut tree);
    }
    drop(tree);

    let total = found.len();
    if total > RESULT_LIMIT {
        found.select_nth_unstable_by_key(RESULT_LIMIT, |&hit| Reverse(hit));
        found.truncate(RESULT_LIMIT);
    }
    found.sort_unstable_by_key(|&hit| Reverse(hit));
    Some(SearchResult { hits: found.into_iter().map(|(_, id)| id).collect(), total })
}
