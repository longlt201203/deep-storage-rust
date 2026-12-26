# Deep Storage

A read-only map of everything on your disks, for Windows. It shows what uses
your space, what changed since the last scan, and which files matter most. It
never modifies, moves or deletes what it scans.

## Run

Requires Windows 10 or 11 and Rust 1.92 or newer.

With the GNU Rust toolchain (`x86_64-pc-windows-gnu`), the build also needs
`dlltool` and `as` from [MSYS2](https://www.msys2.org), because Rust ships
`dlltool` without the assembler. Install them in an MSYS2 shell with
`pacman -S mingw-w64-ucrt-x86_64-binutils`. `.cargo/config.toml` expects MSYS2
in `C:\msys64`; change the path there if yours is elsewhere.

```powershell
cargo run --release
```

The program is written to `target\release\deep-storage.exe`. The first release
build is slow because it uses full link-time optimisation.

To rebuild everything from scratch, without cached build output:

```powershell
.\build-no-cache.cmd
```

Quit the app first. This takes several minutes; for everyday changes,
`cargo run --release` is faster.

## Pages

| Page | Purpose |
|---|---|
| Overview | Choose drives, folders and a scanning mode |
| Explorer | Browse as a list and a treemap; sort, filter, search everything |
| Largest items | Top 500 files, folders, and folders by the files directly inside |
| File types | Space by family, extension and age |
| Changes | What grew, shrank, appeared or vanished between two scans |
| History | Saved scans, opened without scanning again |
| Skipped | Folders that could not be read, and why |
| Settings | Light or dark mode, colour theme, tray behaviour, saved scans to keep, tuning of each mode |

Progress, pause, resume, cancel and the scanning mode are on a bar above every
page and in the tray menu. Closing the window keeps the app in the tray; use
**Quit** in the tray menu to exit.

### Search

Words match names. Combine them with filters:

```
report ext:pdf,docx >10mb
type:video >1gb
is:hidden is:folder
```

`is:` accepts `folder`, `file`, `hidden`, `system`, `cloud` and `link`.

Shortcuts: `Ctrl+F` search, `Alt+Left` back, `Backspace` up, arrows and
`Enter` in lists.

## Themes

Light, dark, or following Windows, combined with one of four colour themes:
Strata, Ocean, Forest and Amethyst. Switch between light and dark at the bottom
of the sidebar; everything else is under Settings > Appearance. File types keep
the same colours in every theme.

## Scanning modes

| Mode | Threads | Active time | Thread priority |
|---|---|---|---|
| Low | 1 | 40% | Background (CPU, disk and memory) |
| Normal | a quarter of the logical cores, 2–6 | 100% | Below normal |
| High | logical cores minus 2, 2–16 | 100% | Normal |

Modes can be switched during a scan and take effect from each thread's next
folder. All values can be changed in Settings.

## Read-only by design

- The only access right requested on a scanned path is `FILE_LIST_DIRECTORY`.
  Files being measured are not opened; their details come from the folder
  listing.
- Links and junctions are recorded but not followed. Cloud folders that would
  download their listing when opened are left alone.
- The app writes only to `%LOCALAPPDATA%\DeepStorage\data` (settings and saved
  scans). "Remove from history" deletes a saved scan there, nothing else.
- Running as administrator is optional. It enables the Windows backup
  privilege, used only to list protected folders.

## How numbers are counted

- **On disk** is allocated space; **File size** is the length of the contents.
- A file with several hard links counts once on disk. This is settled when the
  scan ends, so the total can drop slightly at that point.
- Remaining time is based on the previous scan of the same locations, or on
  the drive's used space. A folder scanned for the first time has no estimate.

## Code

```
src/
  platform/  every Win32 call: listing, volumes, privileges, shell
  scan/      work queue, workers, modes, progress
  model/     file tree, statistics, search, comparison
  store/     settings and saved scans; the only module that writes files
  ui/        pages, theme and widgets
  app.rs     state, and the glue between scans and pages
  task.rs    background jobs for the UI
  tray.rs    notification area icon
```

## Releases

Every push or merge to the `release` branch builds the app on GitHub and
publishes a release with a zip and its SHA-256 checksum. The steps are in
`.github/workflows/release.yml`.

1. In Claude Code, on `main`, run `/release`. It compares `main` with the
   `release` branch on `origin`, chooses the version, and updates
   `CHANGELOG.md`, `Cargo.toml`, `Cargo.lock` and this file. To choose the
   version yourself, use `/release 1.0.0` or `/release minor`.
2. Review the changes, then commit and push `main`.
3. Publish with `git push origin main:release`, or merge `main` into `release`
   with a pull request.

The release gets the version in `Cargo.toml`. If that version was already
released, the last number of the latest release goes up by one instead.

## Limitations

- Windows only.
- A scan in progress is lost when the app quits. Cancelled scans can be viewed
  but are not saved.
- Space used by alternate data streams and file system metadata is not
  counted, so totals can be below the drive's used space.
- The `.exe` file has no embedded icon; the window and tray do.
