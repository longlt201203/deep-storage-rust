//! The app's own files, under `%LOCALAPPDATA%\DeepStorage\data`.
//!
//! This is the only module that writes or deletes anything, and only inside
//! that directory. Scanned locations are never written to.

pub mod settings;
pub mod snapshot;

use std::io;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;

pub fn data_dir() -> Option<PathBuf> {
    ProjectDirs::from("", "", "DeepStorage").map(|dirs| dirs.data_local_dir().to_path_buf())
}

/// Writes next to the target and renames, so a crash cannot leave half a file.
fn write_atomically(
    target: &Path,
    write: impl FnOnce(&mut std::fs::File) -> io::Result<()>,
) -> io::Result<()> {
    let temporary = target.with_extension("tmp");
    let result = std::fs::File::create(&temporary).and_then(|mut file| {
        write(&mut file)?;
        file.sync_all()
    });
    match result {
        Ok(()) => std::fs::rename(&temporary, target),
        Err(error) => {
            let _ = std::fs::remove_file(&temporary);
            Err(error)
        }
    }
}
