//! The file tree: a flat arena built for millions of entries.
//!
//! A node is 48 bytes and all names share one string, so two million files
//! take roughly 150 MB instead of the gigabyte that boxed nodes would need.
//! A directory is always listed in one go, so its children are contiguous.
//! Nodes are only ever appended: a [`NodeId`] stays valid for the tree's life,
//! and a parent always precedes its children.

use std::ops::Range;

use bytemuck::{Pod, Zeroable};
use rustc_hash::FxHashMap;

use super::category::Category;

pub type NodeId = u32;
pub const NONE: NodeId = u32::MAX;
/// Synthetic parent of every scanned location.
pub const ROOT: NodeId = 0;

pub mod flag {
    pub const DIR: u16 = 1 << 0;
    /// Symbolic link, junction or mount point. Recorded, never followed.
    pub const LINK: u16 = 1 << 1;
    pub const HIDDEN: u16 = 1 << 2;
    pub const SYSTEM: u16 = 1 << 3;
    /// The directory could not be (fully) listed.
    pub const DENIED: u16 = 1 << 4;
    /// Another name of a file that is already counted elsewhere.
    pub const HARD_LINK: u16 = 1 << 5;
    /// Contents live in the cloud, not on this disk.
    pub const CLOUD: u16 = 1 << 6;
    pub const COMPRESSED: u16 = 1 << 7;
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
pub struct Node {
    /// Apparent size. Directories hold the sum of their contents.
    pub logical: u64,
    /// Space actually allocated.
    pub disk: u64,
    name_offset: u32,
    pub parent: NodeId,
    first_child: NodeId,
    child_count: u32,
    /// Directories: files below. Files: extension ID.
    files_or_extension: u32,
    /// Directories below. Always zero for files.
    pub dirs: u32,
    /// Unix seconds. Directories hold the newest time below them.
    pub modified: u32,
    name_len: u16,
    pub flags: u16,
}

impl Node {
    pub fn has(&self, flag: u16) -> bool {
        self.flags & flag != 0
    }

    pub fn is_dir(&self) -> bool {
        self.has(flag::DIR)
    }

    /// Number of files at or below this node.
    pub fn files(&self) -> u32 {
        if self.is_dir() { self.files_or_extension } else { 1 }
    }

    pub fn extension(&self) -> u32 {
        if self.is_dir() { 0 } else { self.files_or_extension }
    }

    pub fn size(&self, metric: Metric) -> u64 {
        match metric {
            Metric::Disk => self.disk,
            Metric::Logical => self.logical,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Metric {
    /// What the item occupies on the disk.
    #[default]
    Disk,
    /// What the item reports as its length.
    Logical,
}

/// One directory listing, assembled by a worker without holding any lock.
#[derive(Default)]
pub struct Listing {
    names: String,
    items: Vec<ListingItem>,
}

struct ListingItem {
    name: Range<usize>,
    logical: u64,
    disk: u64,
    modified: u32,
    flags: u16,
}

impl Listing {
    pub fn clear(&mut self) {
        self.names.clear();
        self.items.clear();
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Names that are not valid UTF-16 are stored with replacement characters.
    pub fn push(&mut self, name: &[u16], logical: u64, disk: u64, modified: u32, flags: u16) {
        let start = self.names.len();
        self.names.extend(
            char::decode_utf16(name.iter().copied())
                .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)),
        );
        self.items.push(ListingItem {
            name: start..self.names.len(),
            logical,
            disk,
            modified,
            flags,
        });
    }
}

/// Identifies one name of a file, for finding hard links.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct FileIdentity {
    pub volume: u32,
    pub id: u64,
    pub node: NodeId,
}

#[derive(Debug)]
pub struct TreeFull;

pub struct Extensions {
    names: Vec<Box<str>>,
    categories: Vec<Category>,
    lookup: FxHashMap<Box<str>, u32>,
}

impl Extensions {
    /// Longer suffixes are almost always part of the name, not a type.
    const MAX_LEN: usize = 12;

    fn new() -> Self {
        let mut this =
            Self { names: Vec::new(), categories: Vec::new(), lookup: FxHashMap::default() };
        this.intern("");
        this
    }

    pub fn from_names(names: impl IntoIterator<Item = String>) -> Self {
        let mut this = Self::new();
        for name in names {
            this.intern(&name);
        }
        this
    }

    fn intern(&mut self, lowercase: &str) -> u32 {
        if let Some(&id) = self.lookup.get(lowercase) {
            return id;
        }
        let id = self.names.len() as u32;
        self.names.push(lowercase.into());
        self.categories.push(Category::of_extension(lowercase));
        self.lookup.insert(lowercase.into(), id);
        id
    }

    fn intern_for_file(&mut self, file_name: &str) -> u32 {
        let Some((stem, extension)) = file_name.rsplit_once('.') else {
            return 0;
        };
        if stem.is_empty() || extension.is_empty() || extension.len() > Self::MAX_LEN {
            return 0;
        }
        let mut buffer = [0u8; Self::MAX_LEN];
        let buffer = &mut buffer[..extension.len()];
        buffer.copy_from_slice(extension.as_bytes());
        buffer.make_ascii_lowercase();
        // ASCII lowercasing keeps UTF-8 valid.
        std::str::from_utf8(buffer).map_or(0, |lowercase| self.intern(lowercase))
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn name(&self, id: u32) -> &str {
        self.names.get(id as usize).map_or("", |n| n)
    }

    pub fn category(&self, id: u32) -> Category {
        self.categories.get(id as usize).copied().unwrap_or(Category::Other)
    }

    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.names.iter().map(|n| &**n)
    }
}

pub struct Tree {
    nodes: Vec<Node>,
    names: String,
    pub extensions: Extensions,
}

impl Tree {
    /// Creates the root and one directory per location. Location `i` gets
    /// node `i + 1`.
    pub fn new(locations: &[String]) -> Self {
        let mut root = Node::zeroed();
        root.parent = NONE;
        root.flags = flag::DIR;
        let mut tree =
            Self { nodes: vec![root], names: String::new(), extensions: Extensions::new() };
        let mut listing = Listing::default();
        for location in locations {
            let name: Vec<u16> = location.encode_utf16().collect();
            listing.push(&name, 0, 0, 0, flag::DIR);
        }
        // An empty tree always has room.
        let _ = tree.insert(ROOT, &listing);
        tree
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id as usize]
    }

    pub fn name(&self, id: NodeId) -> &str {
        let node = self.node(id);
        let start = node.name_offset as usize;
        &self.names[start..start + usize::from(node.name_len)]
    }

    pub fn category(&self, node: &Node) -> Category {
        self.extensions.category(node.extension())
    }

    pub fn children(&self, id: NodeId) -> Range<NodeId> {
        let node = self.node(id);
        node.first_child..node.first_child + node.child_count
    }

    /// Where browsing starts: skips the synthetic root for a single location.
    pub fn home(&self) -> NodeId {
        if self.nodes[0].child_count == 1 { 1 } else { ROOT }
    }

    /// From the location down to `id`, inclusive.
    pub fn ancestry(&self, id: NodeId) -> Vec<NodeId> {
        let mut chain = Vec::new();
        let mut current = id;
        while current != NONE && current != ROOT {
            chain.push(current);
            current = self.node(current).parent;
        }
        chain.reverse();
        chain
    }

    pub fn path(&self, id: NodeId) -> String {
        let mut path = String::new();
        for ancestor in self.ancestry(id) {
            if !path.is_empty() && !path.ends_with('\\') {
                path.push('\\');
            }
            path.push_str(self.name(ancestor));
        }
        path
    }

    /// Appends the contents of `parent` and updates every ancestor's totals.
    /// Returns the ID of the first new node; the rest follow in order.
    pub fn insert(&mut self, parent: NodeId, listing: &Listing) -> Result<NodeId, TreeFull> {
        let first = self.nodes.len();
        let name_base = self.names.len();
        let fits = first + listing.items.len() < NONE as usize
            && name_base + listing.names.len() <= u32::MAX as usize;
        if !fits {
            return Err(TreeFull);
        }
        self.names.push_str(&listing.names);

        let (mut logical, mut disk) = (0u64, 0u64);
        let (mut files, mut dirs, mut newest) = (0u32, 0u32, 0u32);
        for item in &listing.items {
            let is_dir = item.flags & flag::DIR != 0;
            let extension = if is_dir {
                dirs += 1;
                0
            } else {
                files += 1;
                self.extensions.intern_for_file(&listing.names[item.name.clone()])
            };
            logical += item.logical;
            disk += item.disk;
            newest = newest.max(item.modified);
            self.nodes.push(Node {
                logical: item.logical,
                disk: item.disk,
                name_offset: (name_base + item.name.start) as u32,
                parent,
                first_child: 0,
                child_count: 0,
                files_or_extension: extension,
                dirs: 0,
                modified: item.modified,
                name_len: item.name.len() as u16,
                flags: item.flags,
            });
        }

        let node = &mut self.nodes[parent as usize];
        node.first_child = first as u32;
        node.child_count = listing.items.len() as u32;

        let mut current = parent;
        while current != NONE {
            let node = &mut self.nodes[current as usize];
            node.logical += logical;
            node.disk += disk;
            node.files_or_extension += files;
            node.dirs += dirs;
            node.modified = node.modified.max(newest);
            current = node.parent;
        }
        Ok(first as NodeId)
    }

    pub fn add_flag(&mut self, id: NodeId, flag: u16) {
        self.nodes[id as usize].flags |= flag;
    }

    /// Counts the space of multiply-linked files once. Returns bytes saved.
    pub fn deduplicate_hard_links(&mut self, identities: &mut [FileIdentity]) -> u64 {
        identities.sort_unstable();
        let mut saved = 0;
        for pair in identities.windows(2) {
            let [a, b] = pair else { continue };
            if (a.volume, a.id) != (b.volume, b.id) {
                continue;
            }
            let duplicate = &mut self.nodes[b.node as usize];
            let size = std::mem::take(&mut duplicate.disk);
            duplicate.flags |= flag::HARD_LINK;
            saved += size;
            let mut current = duplicate.parent;
            while current != NONE {
                let node = &mut self.nodes[current as usize];
                node.disk = node.disk.saturating_sub(size);
                current = node.parent;
            }
        }
        saved
    }

    pub fn shrink_to_fit(&mut self) {
        self.nodes.shrink_to_fit();
        self.names.shrink_to_fit();
    }

    /// Raw storage, for persistence.
    pub fn raw_parts(&self) -> (&[Node], &str) {
        (&self.nodes, &self.names)
    }

    /// Rebuilds a tree from storage. Returns `None` unless every index is in
    /// range, so a damaged file can never cause a panic or a loop later.
    pub fn from_raw_parts(
        nodes: Vec<Node>,
        names: String,
        extensions: Extensions,
    ) -> Option<Self> {
        let count = nodes.len() as u64;
        let root = nodes.first()?;
        if root.parent != NONE || !root.is_dir() {
            return None;
        }
        for (index, node) in nodes.iter().enumerate() {
            let index = index as u64;
            let name_start = node.name_offset as usize;
            let name_end = name_start + usize::from(node.name_len);
            let children_end = u64::from(node.first_child) + u64::from(node.child_count);
            let valid = (index == 0 || u64::from(node.parent) < index)
                && names.is_char_boundary(name_start)
                && names.is_char_boundary(name_end)
                && (node.child_count == 0
                    || (node.is_dir()
                        && u64::from(node.first_child) > index
                        && children_end <= count))
                && (node.is_dir() || (node.files_or_extension as usize) < extensions.len());
            if !valid {
                return None;
            }
        }
        Some(Self { nodes, names, extensions })
    }
}
