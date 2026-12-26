//! Bulk directory listing.
//!
//! `GetFileInformationByHandleEx(FileIdBothDirectoryInfo)` returns name, size,
//! allocated size, attributes, timestamps, reparse tag *and* file ID for many
//! entries per system call. That gives true on-disk usage and hard-link
//! detection without opening a single file, which `std::fs` cannot do.
//! File systems that lack the information class fall back to `std::fs`.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::MetadataExt;
use std::ptr::{addr_of, null, null_mut};

use windows_sys::Win32::Foundation::{ERROR_NO_MORE_FILES, GetLastError};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_BOTH_DIR_INFO,
    FILE_LIST_DIRECTORY, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FileIdBothDirectoryInfo, GetFileInformationByHandleEx, OPEN_EXISTING,
};

use super::Handle;

/// Bit set in reparse tags that stand in for another name (symlinks,
/// junctions, mount points). Following those would double count or loop.
const NAME_SURROGATE_BIT: u32 = 0x2000_0000;
const TAG_SYMLINK: u32 = 0xA000_000C;

/// Errors meaning "this file system does not implement the information class".
const UNSUPPORTED: [u32; 4] = [1, 50, 87, 124];

pub struct Entry<'a> {
    pub name: &'a [u16],
    pub attributes: u32,
    pub reparse_tag: u32,
    pub logical: u64,
    pub allocated: Option<u64>,
    /// Zero when unknown.
    pub file_id: u64,
    /// Seconds since the Unix epoch.
    pub modified: u32,
}

impl Entry<'_> {
    pub fn is_name_surrogate(&self) -> bool {
        self.reparse_tag & NAME_SURROGATE_BIT != 0
    }
}

/// Reusable, suitably aligned listing buffer. 64 KiB is the largest size SMB
/// servers accept.
pub struct ListBuffer(Vec<u64>);

impl ListBuffer {
    pub fn new() -> Self {
        Self(vec![0; 64 * 1024 / 8])
    }
}

/// Lists `path` (verbatim form, no trailing NUL), calling `sink` per entry.
/// Entries delivered before an error are valid.
pub fn list(
    path: &[u16],
    buffer: &mut ListBuffer,
    sink: &mut dyn FnMut(Entry<'_>),
) -> Result<(), u32> {
    let mut nul_terminated = Vec::with_capacity(path.len() + 1);
    nul_terminated.extend_from_slice(path);
    nul_terminated.push(0);

    // SAFETY: the path is NUL-terminated and outlives the call.
    let raw = unsafe {
        CreateFileW(
            nul_terminated.as_ptr(),
            FILE_LIST_DIRECTORY,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            null_mut(),
        )
    };
    let Some(dir) = Handle::new(raw) else {
        // SAFETY: trivially safe; reads thread-local state.
        return Err(unsafe { GetLastError() });
    };

    let byte_len = buffer.0.len() * 8;
    let mut first = true;
    loop {
        // SAFETY: the buffer is writable for `byte_len` bytes and 8-aligned.
        let ok = unsafe {
            GetFileInformationByHandleEx(
                dir.raw(),
                FileIdBothDirectoryInfo,
                buffer.0.as_mut_ptr().cast(),
                byte_len as u32,
            )
        };
        if ok == 0 {
            // SAFETY: as above.
            let error = unsafe { GetLastError() };
            return match error {
                ERROR_NO_MORE_FILES => Ok(()),
                e if first && UNSUPPORTED.contains(&e) => list_with_std(path, sink),
                e => Err(e),
            };
        }
        first = false;
        // SAFETY: the kernel just filled the buffer with a valid entry chain.
        unsafe { walk_entries(buffer.0.as_ptr().cast(), sink) };
    }
}

/// # Safety
/// `base` must point at a `FILE_ID_BOTH_DIR_INFO` chain written by the kernel.
unsafe fn walk_entries(base: *const u8, sink: &mut dyn FnMut(Entry<'_>)) {
    let mut cursor = base;
    loop {
        let info = cursor.cast::<FILE_ID_BOTH_DIR_INFO>();
        // Fields are read through raw pointers: the last entry may be shorter
        // than the declared struct, so a reference to all of it is not valid.
        // SAFETY: every entry is 8-aligned with a complete fixed-size header,
        // followed by `FileNameLength` bytes of name.
        let (next, name, entry) = unsafe {
            let name_bytes = addr_of!((*info).FileNameLength).read() as usize;
            let name = std::slice::from_raw_parts(
                addr_of!((*info).FileName).cast::<u16>(),
                name_bytes / 2,
            );
            let attributes = addr_of!((*info).FileAttributes).read();
            // For reparse points the EA size field carries the reparse tag.
            let reparse_tag = if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                addr_of!((*info).EaSize).read()
            } else {
                0
            };
            let file_id = addr_of!((*info).FileId).read();
            let entry = Entry {
                name,
                attributes,
                reparse_tag,
                logical: addr_of!((*info).EndOfFile).read().max(0) as u64,
                allocated: Some(addr_of!((*info).AllocationSize).read().max(0) as u64),
                file_id: if file_id == -1 { 0 } else { file_id as u64 },
                modified: filetime_to_unix(addr_of!((*info).LastWriteTime).read()),
            };
            (addr_of!((*info).NextEntryOffset).read(), name, entry)
        };
        if !is_dot_entry(name) {
            sink(entry);
        }
        if next == 0 {
            return;
        }
        // SAFETY: the kernel guarantees another entry at this offset.
        cursor = unsafe { cursor.add(next as usize) };
    }
}

fn list_with_std(path: &[u16], sink: &mut dyn FnMut(Entry<'_>)) -> Result<(), u32> {
    let code = |e: std::io::Error| e.raw_os_error().unwrap_or(0) as u32;
    let mut first_error = None;
    for item in std::fs::read_dir(OsString::from_wide(path)).map_err(code)? {
        let entry = match item {
            Ok(entry) => entry,
            Err(e) => {
                first_error.get_or_insert(code(e));
                continue;
            }
        };
        let name: Vec<u16> = entry.file_name().encode_wide().collect();
        // On Windows this is served from the listing, with no extra I/O.
        let meta = match entry.metadata() {
            Ok(meta) => meta,
            Err(e) => {
                first_error.get_or_insert(code(e));
                continue;
            }
        };
        sink(Entry {
            name: &name,
            attributes: meta.file_attributes(),
            reparse_tag: if meta.file_type().is_symlink() { TAG_SYMLINK } else { 0 },
            logical: meta.file_size(),
            allocated: None,
            file_id: 0,
            modified: filetime_to_unix(meta.last_write_time() as i64),
        });
    }
    first_error.map_or(Ok(()), Err)
}

fn is_dot_entry(name: &[u16]) -> bool {
    const DOT: u16 = b'.' as u16;
    matches!(name, [DOT] | [DOT, DOT])
}

fn filetime_to_unix(filetime: i64) -> u32 {
    const EPOCH_DIFFERENCE: i64 = 11_644_473_600;
    (filetime / 10_000_000 - EPOCH_DIFFERENCE).clamp(0, i64::from(u32::MAX)) as u32
}

/// `C:\x` becomes `\\?\C:\x`, lifting the 260 character limit and disabling
/// name normalisation so that names such as `nul` or `a.` stay reachable.
pub fn to_verbatim(path: &str) -> Vec<u16> {
    let path = path.replace('/', "\\");
    let full = if path.starts_with(r"\\?\") {
        path
    } else if let Some(unc) = path.strip_prefix(r"\\") {
        format!(r"\\?\UNC\{unc}")
    } else {
        format!(r"\\?\{path}")
    };
    full.encode_utf16().collect()
}

/// A readable reason for a Win32 error code.
pub fn describe_error(code: u32) -> String {
    match code {
        2 | 3 => "Disappeared during the scan".into(),
        5 => "Access denied".into(),
        21 => "Device not ready".into(),
        32 => "In use by another process".into(),
        1920 => "Cannot be accessed by the system".into(),
        _ => std::io::Error::from_raw_os_error(code as i32).to_string(),
    }
}
