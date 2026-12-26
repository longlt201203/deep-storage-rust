# Changelog

What changed in each version of Deep Storage, newest first.

## 0.1.0 - 2026-12-26

The first version.

### Added

**Scanning**

- Scan whole drives or chosen folders, including hidden and system files.
- Start, pause, resume and cancel a scan, and switch between the Low, Normal
  and High modes while it runs. Each mode can be tuned in Settings.
- Follow progress, elapsed and remaining time, files and folders found, and the
  app's own CPU, memory and disk use.
- Keep scanning from the notification area while the window is closed.
- See which folders could not be read, and why. Restarting as administrator
  makes most of them readable.

**Exploring**

- Browse folders as a sortable list and a treemap.
- Search every scanned name, with filters such as `ext:pdf`, `type:video`,
  `>100mb` and `is:hidden`.
- Rank the 500 largest files and folders.
- See how space is divided by file type, extension and age.
- Switch between space used on disk and file size. Files with several hard
  links count once on disk.

**History**

- Reopen completed scans without scanning again.
- Compare two scans to see what grew, shrank, appeared or vanished.

**Appearance**

- Use light or dark mode, or follow Windows.
- Choose between four colour themes: Strata, Ocean, Forest and Amethyst.

### Security

- Scanned files and folders are never changed, moved or deleted. The app writes
  only its own settings and saved scans.
