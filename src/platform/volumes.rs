//! Drive discovery.

use std::ptr::null_mut;

use sysinfo::{DiskKind, DiskRefreshKind, Disks};
use windows_sys::Win32::Storage::FileSystem::GetVolumeInformationW;
use windows_sys::Win32::System::SystemServices::FILE_SUPPORTS_HARD_LINKS;

use super::wide;

#[derive(Clone, Debug)]
pub struct Volume {
    /// Root path such as `C:\`.
    pub root: String,
    pub label: String,
    pub file_system: String,
    pub medium: &'static str,
    pub removable: bool,
    pub total: u64,
    pub free: u64,
}

impl Volume {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }

    pub fn used_fraction(&self) -> f32 {
        if self.total == 0 { 0.0 } else { (self.used() as f64 / self.total as f64) as f32 }
    }

    pub fn title(&self) -> String {
        let letter = self.root.trim_end_matches('\\');
        if self.label.is_empty() {
            format!("Local Disk ({letter})")
        } else {
            format!("{} ({letter})", self.label)
        }
    }
}

/// May block while sleeping or network drives wake up; call off the UI thread.
pub fn list() -> Vec<Volume> {
    let kinds = DiskRefreshKind::nothing().with_kind().with_storage();
    let Ok(disks) = Disks::new_with_refreshed_list_specifics(kinds) else {
        return Vec::new();
    };
    let mut volumes: Vec<Volume> = disks
        .iter()
        .filter(|disk| disk.total_space() > 0)
        .map(|disk| Volume {
            root: disk.mount_point().to_string_lossy().into_owned(),
            label: disk.name().to_string_lossy().into_owned(),
            file_system: disk.file_system().to_string_lossy().into_owned(),
            medium: match disk.kind() {
                DiskKind::SSD => "SSD",
                DiskKind::HDD => "HDD",
                _ => "Drive",
            },
            removable: disk.is_removable(),
            total: disk.total_space(),
            free: disk.available_space(),
        })
        .collect();
    volumes.sort_by(|a, b| a.root.cmp(&b.root));
    volumes.dedup_by(|a, b| a.root == b.root);
    volumes
}

/// Facts about the volume behind a path that affect how it is scanned.
#[derive(Clone, Copy, Default)]
pub struct VolumeTraits {
    pub serial: u32,
    /// Whether file IDs can be trusted to identify hard links.
    pub hard_links: bool,
}

pub fn traits_of(path: &str) -> VolumeTraits {
    let is_drive_path = path.as_bytes().get(1) == Some(&b':') && path.is_char_boundary(2);
    if !is_drive_path {
        return VolumeTraits::default();
    }
    let root = wide(&format!("{}\\", &path[..2]));
    let (mut serial, mut flags) = (0u32, 0u32);
    // SAFETY: `root` is NUL-terminated; unused outputs are null as documented.
    let ok = unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            null_mut(),
            0,
            &mut serial,
            null_mut(),
            &mut flags,
            null_mut(),
            0,
        )
    };
    if ok == 0 {
        return VolumeTraits::default();
    }
    VolumeTraits { serial, hard_links: flags & FILE_SUPPORTS_HARD_LINKS != 0 }
}
