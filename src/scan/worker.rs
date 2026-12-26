//! What each scanning thread does.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN,
    FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    FILE_ATTRIBUTE_SPARSE_FILE, FILE_ATTRIBUTE_SYSTEM,
};

use super::session::{DirTask, Shared};
use crate::model::tree::{FileIdentity, Listing, NodeId, flag};
use crate::platform::enumerate::{self, Entry, ListBuffer};
use crate::platform::privilege::Priority;

const BACKSLASH: u16 = b'\\' as u16;
const CLOUD_ATTRIBUTES: u32 = FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
    | FILE_ATTRIBUTE_RECALL_ON_OPEN
    | FILE_ATTRIBUTE_OFFLINE;

/// Buffers reused from one directory to the next.
struct Scratch {
    buffer: ListBuffer,
    listing: Listing,
    /// Subdirectories to descend into: position in the listing, and name.
    folders: Vec<(u32, Vec<u16>)>,
    identities: Vec<(u32, u64)>,
    tasks: Vec<DirTask>,
}

pub fn run(shared: &Shared, index: usize) {
    let mut scratch = Scratch {
        buffer: ListBuffer::new(),
        listing: Listing::default(),
        folders: Vec::new(),
        identities: Vec::new(),
        tasks: Vec::new(),
    };
    let mut applied: Option<Priority> = None;
    let mut busy = Duration::ZERO;

    while let Some(task) = shared.next_task(index) {
        let tuning = shared.tuning();
        if applied != Some(tuning.priority) {
            tuning.priority.apply(applied);
            applied = Some(tuning.priority);
        }

        let started = Instant::now();
        scratch.tasks.clear();
        // A failure in one directory must not leave the others waiting forever.
        let outcome = catch_unwind(AssertUnwindSafe(|| scan_directory(shared, &task, &mut scratch)));
        if outcome.is_err() {
            shared.report(&task.path, "Internal error while reading this folder".into());
        }
        shared.complete(&mut scratch.tasks);
        busy += started.elapsed();

        if tuning.duty < 100 && busy >= Duration::from_millis(10) {
            let rest = busy.mul_f64(f64::from(100 - tuning.duty) / f64::from(tuning.duty));
            std::thread::sleep(rest.min(Duration::from_millis(250)));
            busy = Duration::ZERO;
        }
    }
}

fn scan_directory(shared: &Shared, task: &DirTask, scratch: &mut Scratch) {
    let Scratch { buffer, listing, folders, identities, tasks } = scratch;
    listing.clear();
    folders.clear();
    identities.clear();
    shared.set_current(&task.path);

    let (mut file_count, mut folder_count, mut disk) = (0u64, 0u64, 0u64);
    let result = enumerate::list(&task.path, buffer, &mut |entry| {
        let position = listing.len() as u32;
        let item = classify(&entry);
        if item.flags & flag::DIR != 0 {
            folder_count += 1;
            if item.descend {
                folders.push((position, entry.name.to_vec()));
            }
        } else {
            file_count += 1;
            disk += item.disk;
            if task.volume.hard_links && entry.file_id != 0 && item.disk > 0 {
                identities.push((position, entry.file_id));
            }
        }
        listing.push(entry.name, item.logical, item.disk, entry.modified, item.flags);
    });

    let inserted = {
        let mut tree = shared.tree.write();
        if result.is_err() {
            tree.add_flag(task.node, flag::DENIED);
        }
        if listing.len() == 0 { Ok(0) } else { tree.insert(task.node, listing) }
    };
    if let Err(code) = result {
        shared.report(&task.path, enumerate::describe_error(code));
    }
    let Ok(first) = inserted else {
        shared.report(&task.path, "Too many entries to keep in memory".into());
        return;
    };

    let counters = &shared.counters;
    counters.files.fetch_add(file_count, Ordering::Relaxed);
    counters.folders.fetch_add(folder_count, Ordering::Relaxed);
    counters.disk.fetch_add(disk, Ordering::Relaxed);

    if !identities.is_empty() {
        let volume = task.volume.serial;
        shared.identities.lock().extend(identities.iter().map(|&(position, id)| FileIdentity {
            volume,
            id,
            node: first + position as NodeId,
        }));
    }
    // Reversed because the queue is a stack: the first folder is read next.
    tasks.extend(folders.drain(..).rev().map(|(position, name)| DirTask {
        path: join(&task.path, &name),
        node: first + position as NodeId,
        volume: task.volume,
    }));
}

struct Classified {
    flags: u16,
    logical: u64,
    disk: u64,
    descend: bool,
}

fn classify(entry: &Entry<'_>) -> Classified {
    let has = |attribute: u32| entry.attributes & attribute != 0;
    let mut flags = 0;
    if has(FILE_ATTRIBUTE_HIDDEN) {
        flags |= flag::HIDDEN;
    }
    if has(FILE_ATTRIBUTE_SYSTEM) {
        flags |= flag::SYSTEM;
    }
    if has(FILE_ATTRIBUTE_COMPRESSED) {
        flags |= flag::COMPRESSED;
    }
    if has(CLOUD_ATTRIBUTES) {
        flags |= flag::CLOUD;
    }
    let is_link = entry.is_name_surrogate();
    if is_link {
        flags |= flag::LINK;
    }

    if has(FILE_ATTRIBUTE_DIRECTORY) {
        flags |= flag::DIR;
        // Opening a recall-on-open folder would fetch its listing from the
        // network, so it is recorded but left alone.
        let descend = !is_link && !has(FILE_ATTRIBUTE_RECALL_ON_OPEN);
        return Classified { flags, logical: 0, disk: 0, descend };
    }
    if is_link {
        return Classified { flags, logical: 0, disk: 0, descend: false };
    }

    let may_be_smaller =
        has(CLOUD_ATTRIBUTES | FILE_ATTRIBUTE_SPARSE_FILE | FILE_ATTRIBUTE_COMPRESSED);
    let disk = match entry.allocated {
        // Some network file systems report no allocation at all.
        Some(0) if !may_be_smaller => entry.logical,
        Some(allocated) => allocated,
        None if has(CLOUD_ATTRIBUTES) => 0,
        None => entry.logical,
    };
    Classified { flags, logical: entry.logical, disk, descend: false }
}

fn join(parent: &[u16], name: &[u16]) -> Vec<u16> {
    let mut path = Vec::with_capacity(parent.len() + name.len() + 1);
    path.extend_from_slice(parent);
    if parent.last() != Some(&BACKSLASH) {
        path.push(BACKSLASH);
    }
    path.extend_from_slice(name);
    path
}
