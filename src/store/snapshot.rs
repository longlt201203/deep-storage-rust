//! Saved scans.
//!
//! Layout: magic, format version, length-prefixed JSON summary, then one LZ4
//! frame with the node array, names, extensions and issues. The summary sits
//! outside the compressed part so that listing history reads only a few
//! hundred bytes per file. The node array is stored as it lies in memory,
//! which makes loading a decompression plus one validation pass.

use std::fs::File;
use std::io::{self, BufReader, Read, Write};
use std::path::PathBuf;
use std::time::Duration;

use bytemuck::Zeroable;
use lz4_flex::frame::{FrameDecoder, FrameEncoder, FrameInfo};
use serde::{Deserialize, Serialize};

use super::{data_dir, write_atomically};
use crate::model::tree::{Extensions, Node, ROOT, Tree};
use crate::scan::Issue;
use crate::scan::mode::ScanMode;

const MAGIC: [u8; 4] = *b"DSTG";
const VERSION: u32 = 1;
const EXTENSION: &str = "dstg";
const MAX_SUMMARY_BYTES: u32 = 1024 * 1024;
/// LZ4 cannot expand data by more than this factor.
const MAX_LZ4_RATIO: u64 = 255;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Summary {
    pub locations: Vec<String>,
    /// Unix seconds.
    pub finished_at: i64,
    pub duration: Duration,
    pub mode: ScanMode,
    pub elevated: bool,
    pub files: u64,
    pub folders: u64,
    pub logical: u64,
    pub disk: u64,
    pub issue_count: u64,
}

impl Summary {
    pub fn title(&self) -> String {
        self.locations.join(", ")
    }

    pub fn same_locations(&self, locations: &[String]) -> bool {
        self.locations.len() == locations.len()
            && self.locations.iter().zip(locations).all(|(a, b)| a.eq_ignore_ascii_case(b))
    }

    pub fn shares_location(&self, locations: &[String]) -> bool {
        self.locations.iter().any(|a| locations.iter().any(|b| a.eq_ignore_ascii_case(b)))
    }
}

#[derive(Clone, Debug)]
pub struct SavedScan {
    pub file: PathBuf,
    pub file_size: u64,
    pub summary: Summary,
}

fn snapshots_dir() -> Option<PathBuf> {
    data_dir().map(|dir| dir.join("scans"))
}

/// Newest first. Files that are not readable snapshots are skipped.
pub fn list() -> Vec<SavedScan> {
    let Some(entries) = snapshots_dir().and_then(|dir| std::fs::read_dir(dir).ok()) else {
        return Vec::new();
    };
    let mut scans: Vec<SavedScan> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == EXTENSION))
        .filter_map(|file| {
            let mut reader = BufReader::new(File::open(&file).ok()?);
            let summary = read_summary(&mut reader).ok()?;
            let file_size = file.metadata().map_or(0, |m| m.len());
            Some(SavedScan { file, file_size, summary })
        })
        .collect();
    scans.sort_by_key(|scan| std::cmp::Reverse(scan.summary.finished_at));
    scans
}

pub fn save(tree: &Tree, summary: &Summary, issues: &[Issue]) -> io::Result<()> {
    let dir = snapshots_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no local data folder"))?;
    std::fs::create_dir_all(&dir)?;
    let summary_json = serde_json::to_vec(summary)?;
    let issues_json = serde_json::to_vec(issues)?;
    // Milliseconds keep names unique across quick successive scans.
    let name = format!("{}.{EXTENSION}", jiff::Timestamp::now().as_millisecond());

    write_atomically(&dir.join(name), |file| {
        file.write_all(&MAGIC)?;
        file.write_all(&VERSION.to_le_bytes())?;
        file.write_all(&(summary_json.len() as u32).to_le_bytes())?;
        file.write_all(&summary_json)?;

        let info = FrameInfo::new().content_checksum(true);
        let mut encoder = FrameEncoder::with_frame_info(info, file);
        let (nodes, names) = tree.raw_parts();
        write_block(&mut encoder, bytemuck::cast_slice(nodes))?;
        write_block(&mut encoder, names.as_bytes())?;
        let extensions: Vec<&str> = tree.extensions.iter().collect();
        write_block(&mut encoder, &serde_json::to_vec(&extensions)?)?;
        write_block(&mut encoder, &issues_json)?;
        encoder.finish().map_err(io::Error::from)?;
        Ok(())
    })
}

pub fn load(scan: &SavedScan) -> io::Result<(Tree, Vec<Issue>)> {
    let mut reader = BufReader::with_capacity(256 * 1024, File::open(&scan.file)?);
    read_summary(&mut reader)?;
    let limit = scan.file_size.saturating_mul(MAX_LZ4_RATIO);
    let mut decoder = FrameDecoder::new(reader);

    let node_bytes = read_length(&mut decoder, limit)?;
    if node_bytes % size_of::<Node>() != 0 {
        return Err(damaged());
    }
    let mut nodes = vec![Node::zeroed(); node_bytes / size_of::<Node>()];
    decoder.read_exact(bytemuck::cast_slice_mut(&mut nodes))?;
    let names = String::from_utf8(read_block(&mut decoder, limit)?).map_err(|_| damaged())?;
    let extensions: Vec<String> = serde_json::from_slice(&read_block(&mut decoder, limit)?)?;
    let issues: Vec<Issue> = serde_json::from_slice(&read_block(&mut decoder, limit)?)?;
    // Reading to the end makes the decoder verify the checksum.
    io::copy(&mut decoder, &mut io::sink())?;

    let extensions = Extensions::from_names(extensions);
    let tree = Tree::from_raw_parts(nodes, names, extensions).ok_or_else(damaged)?;
    Ok((tree, issues))
}

/// Removes a saved scan from the app's own history.
pub fn delete(scan: &SavedScan) -> io::Result<()> {
    let inside_history = snapshots_dir().is_some_and(|dir| scan.file.parent() == Some(dir.as_path()));
    if !inside_history {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "not a saved scan"));
    }
    std::fs::remove_file(&scan.file)
}

/// Keeps the newest `keep` scans of these locations.
pub fn prune(locations: &[String], keep: usize) {
    for scan in list().iter().filter(|s| s.summary.same_locations(locations)).skip(keep) {
        // A file that cannot be removed now is retried after the next scan.
        let _ = delete(scan);
    }
}

/// Totals for a summary, taken from the finished tree.
pub fn totals(tree: &Tree) -> (u64, u64, u64, u64) {
    let root = tree.node(ROOT);
    (u64::from(root.files()), u64::from(root.dirs), root.logical, root.disk)
}

fn read_summary(reader: &mut impl Read) -> io::Result<Summary> {
    let mut header = [0u8; 12];
    reader.read_exact(&mut header)?;
    let field = |at: usize| {
        u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
    };
    let length = field(8);
    if header[..4] != MAGIC || field(4) != VERSION || length > MAX_SUMMARY_BYTES {
        return Err(damaged());
    }
    let mut json = vec![0; length as usize];
    reader.read_exact(&mut json)?;
    Ok(serde_json::from_slice(&json)?)
}

fn write_block(writer: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    writer.write_all(&(bytes.len() as u64).to_le_bytes())?;
    writer.write_all(bytes)
}

fn read_length(reader: &mut impl Read, limit: u64) -> io::Result<usize> {
    let mut length = [0u8; 8];
    reader.read_exact(&mut length)?;
    let length = u64::from_le_bytes(length);
    // Rejects absurd lengths before allocating for them.
    if length > limit { Err(damaged()) } else { Ok(length as usize) }
}

fn read_block(reader: &mut impl Read, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; read_length(reader, limit)?];
    reader.read_exact(&mut bytes)?;
    Ok(bytes)
}

fn damaged() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "This saved scan is damaged or from another version")
}
