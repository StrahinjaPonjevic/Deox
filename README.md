<p align="center">
  <img src="app/assets/icon.png" alt="" width="112">
</p>

<h1 align="center">Deox</h1>

<p align="center"><b>See what fills your Windows disk, and clean it up without the risk.</b></p>

<div align="center">

[![Latest release](https://img.shields.io/github/v/release/StrahinjaPonjevic/Deox)](https://github.com/StrahinjaPonjevic/Deox/releases/latest)
[![Tests](https://img.shields.io/github/actions/workflow/status/StrahinjaPonjevic/Deox/ci.yml?branch=main&label=tests)](https://github.com/StrahinjaPonjevic/Deox/actions/workflows/ci.yml)
[![MIT License](https://img.shields.io/github/license/StrahinjaPonjevic/Deox)](LICENSE)
![Windows 10 and 11](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0078D4)

</div>

<p align="center">
  <img src="docs/intro.gif" alt="A user folder as a 3D city of its files: Deox scans it, shows where the space went, explains what can go, moves it to the Recycle Bin and turns into its logo" width="880">
</p>

<p align="center">
  <a href="https://github.com/StrahinjaPonjevic/Deox/releases/latest"><b>Download for Windows</b></a> · one file, no installer
</p>

- **Fast.** A whole `C:` drive, about 680,000 files, in around 4 seconds on a laptop with an NVMe SSD.
- **Every suggestion explained.** Each item says why it is there and how safe it is to remove.
- **Nothing lost by accident.** Items go to the Recycle Bin, never straight to deletion, and a preview runs every check first.
- **Yours alone.** Everything runs locally: no account, no network access, no telemetry.

## What it does

Deox scans a disk or folder on Windows 10 or 11 and shows what takes space and is probably unnecessary: temporary files, application caches, development artifacts such as `node_modules` and build output, large files that were forgotten (archives, disc images, virtual disks and installers over 100 MB in your user folder, unchanged for six months), duplicate files, empty folders and files, and preinstalled bloatware. Every item comes with a reason and a safety level.

**Deox suggests, you decide.** Nothing is deleted without your confirmation, and cleaning only moves items to the Recycle Bin. Emptying the bin is a separate step: *Empty Recycle Bin* (after a move, or in *History*) shows how much it holds and asks first, because that cannot be undone. Everything runs locally; there is no network access and no telemetry.

A running scan can be paused and resumed (Space) or cancelled.

**Quick scan** reads only where clutter collects (temporary files, `%LOCALAPPDATA%`, application and package caches, Downloads) and takes seconds. It lists suggestions only: it does not look for duplicates or measure whole folders, so there is nothing to explore.

![Disk Explorer: a directory tree and a list of file types above a treemap of the scanned folder](docs/explorer.png)

Results open in **Disk Explorer**. Above is a directory tree of every folder and file, largest first, with sizes, shares, file counts and the time of the last change; arrow keys walk it. Below is a treemap: folders and files are rectangles sized by the space they take, tinted where Deox suggests removing them (Safe or Review). Selecting in one shows the same place in the other. Beside the tree, a list shows how much space each file extension takes; click one to point its files out in the map. The map is colored by file type (the three largest types, the rest neutral) or by cleanup status. Click a rectangle to open its folder, or send it to the **Cleanup** tab as a filter. A right click on a row or a rectangle also offers *Open in Explorer* and *Copy path*. The Cleanup tab lists the suggestions, and its title shows how many items are selected.

![Cleanup: suggestions grouped by kind, each with its size, safety level and place](docs/cleanup.png)

Duplicate files are listed in groups: the copy that stays, a protected one if there is any and otherwise the oldest, and under it the spare copies, which are never preselected. A spare copy is moved only while the kept one is unchanged since the scan and is not being removed itself, alone or with its folder. Files that are only in cloud storage, such as OneDrive files not downloaded to this computer, are not compared, because reading them would download them.

You choose which copy stays: *Keep this copy instead* (right click on a spare copy) changes one group, and *Keep…* beside *Duplicate files* keeps the oldest, the newest or the shortest path in every group, except where the kept copy is a protected one. Folders that hold your originals can be made **reference folders** (right click on a duplicate, or *Reference folders* in the Cleanup tab): a copy there is the one kept, and nothing in them is suggested at all. The list is kept in `%LOCALAPPDATA%\Deox\data\reference-folders.txt`.

Browser caches are covered for the profiles of Chrome, Edge, Brave and Vivaldi, for Opera and for Firefox. Only cache folders are suggested: bookmarks, passwords, history and website data are left alone.

*Ignore this path* (right click, or the button under the map) takes a file or folder out of the suggestions, now and in later scans, along with any folder that holds it. The list is kept in `%LOCALAPPDATA%\Deox\data\ignored.txt`; *Ignored paths* in the Cleanup tab shows it and takes entries back.

*Rules* in the Cleanup tab lists every cleanup rule, built-in and your own, and lets you switch any of them off. The names of the switched off ones are kept in `%LOCALAPPDATA%\Deox\data\switched-off-rules.txt`. Duplicates, orphaned app data and installed programs are not found by rules.

## Safety levels

| Level | Meaning |
|-------|---------|
| Safe | Regenerated automatically; preselected. |
| Review | Probably unneeded, but worth a look first; never preselected. |
| Info | Installed programs. Deox only reports them; removal goes through the program's own uninstaller. |

System and personal folders (Windows, Program Files, ProgramData, Documents, Pictures, Desktop, Videos, AppData\Roaming, OneDrive) are protected and are checked again at the moment of deletion. They are measured and shown in Disk Explorer, but nothing in them is suggested for removal, apart from a short list of caches and temporary folders. Sizes count every name of a hard-linked file, so a whole drive can add up to more than it uses. Links and junctions are never followed. An item that changed since the scan is skipped. Nothing inside a Recycle Bin is suggested or compared for duplicates. Every action is appended to `%LOCALAPPDATA%\Deox\data\actions.log`; *History* in the top bar lists them, newest first, with what was moved, skipped, refused or emptied.

"Preview only" is on by default in the confirmation window: it runs every check and reports what would happen without touching anything.

## Download

Each release on the [Releases](https://github.com/StrahinjaPonjevic/Deox/releases) page has `deox-<version>-windows-x64.exe`, a single program that needs no installation, and its SHA-256 checksum. It runs on 64-bit Windows 10 and 11, and is developed and tested on Windows 11. To check the download in PowerShell:

```powershell
(Get-FileHash .\deox-<version>-windows-x64.exe -Algorithm SHA256).Hash
```

The result must match the text in the `.sha256` file (letter case aside).

The program is not code-signed yet, so on the first start Windows may say *Windows protected your PC*. Choose *More info*, then *Run anyway*. The checksum above, the source in this repository and the release workflow that built the file show what you are running.

## Build and run

Requires a recent stable Rust toolchain on Windows.

```bash
cargo run --release -p deox
cargo test --workspace
```

The pictures in `docs/` are drawn by the app itself from a made-up user folder. After a change to the screens, make them again with `$env:DEOX_README = 1; cargo test -p deox readme_pictures` (needs a GPU). The intro animation is a [Remotion](https://www.remotion.dev) project in `docs/intro` that shows the same folder as a 3D city of its files: run `npm install`, then `npm run gif` there (needs Node.js and a GPU). The app icon is drawn from [app/assets/icon.svg](app/assets/icon.svg): after a change, `npm run icon` in the same folder writes `icon.ico` and `icon.png` beside it.

To publish a release, push a tag that starts with `v`, such as `v0.1.0`. The release workflow tests the code, builds the program and attaches it to a new GitHub release for that tag.

## Extending the rules

Rules are data, not code.

To add rules of your own without rebuilding, put `.toml` files in `%LOCALAPPDATA%\Deox\data\rules`; they are read at the start of every scan. They add to the built-in rules: where both name the same path, the built-in one counts. What your rules find is never preselected (a rule that says `Safe` counts as `Review`), protected folders stay protected, and a file with a mistake is skipped as a whole, with the reason shown after the scan.

To change the built-in rules, edit [core/rules/categories.toml](core/rules/categories.toml) for cleanup rules and [core/rules/bloatware.toml](core/rules/bloatware.toml) for programs worth a second look, then rebuild (the files are embedded at compile time). Both kinds of file use the same format:

```toml
[[rule]]
name = "User temporary files"
category = "Temp"            # Temp, AppCache, DevArtifact, OldLarge
confidence = "Safe"          # Safe or Review
path_glob = '%TEMP%\*'       # single quotes keep `\`; case-insensitive; * crosses folders
min_age_days = 7             # leave anything touched more recently
reason = "Shown to the user next to the item."
```

More fields narrow a rule: `min_size_mb` leaves smaller matches alone, `exclude_glob` names paths the rule skips although `path_glob` matches them, and `skip_in_use = true` leaves out files another program has open. With `kind = "dir"` a matching folder becomes a single finding, offered only when nothing around it changed for `min_age_days`. Such a rule can also ask for a project file with `beside_glob`: `bin` and `obj`, for instance, count as .NET build output only next to a `.csproj`. A rule that points into a protected folder has no effect unless the folder is on the allowlist in [core/src/protect.rs](core/src/protect.rs).

## Contributing

A new cleanup rule is the easiest way to help: it is a few lines of data, and you can try it without building Deox. [CONTRIBUTING.md](CONTRIBUTING.md) shows how, and how to report a bug or change the code.

## License

Deox is released under the [MIT License](LICENSE). The bundled fonts are licensed separately under the SIL Open Font License 1.1: [Lato](app/assets/fonts/OFL-Lato.txt) and [JetBrains Mono](app/assets/fonts/OFL-JetBrainsMono.txt).
