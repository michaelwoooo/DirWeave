<p align="center">
  <img src="crates/app/assets/brand/dirweave-96.png" width="80" alt="DirWeave icon">
</p>
<h1 align="center">DirWeave</h1>
<p align="center">A Windows file manager with a classic dual-pane layout by default</p>
<p align="center">
  <a href="README.md">简体中文</a> · <strong>English</strong><br>
  <a href="https://github.com/michaelwoooo/DirWeave/releases"><strong>Download for Windows x64</strong></a> ·
  <a href="CHANGELOG.md">Changelog</a> ·
  <a href="installer/DirWeave.md">Build instructions (中文)</a>
</p>

Keep your source folder on the left and the destination on the right. Each pane has its own tabs, so you can switch projects on one side without losing your place on the other.

![DirWeave Classic with design assets on the left, delivery files on the right and recent changes highlighted in green](.github/assets/dirweave-classic.png)

## Download and install

DirWeave supports **Windows 10 version 1809 or later and Windows 11 (x64)**. Choose one executable under **Assets** on the [DirWeave releases page](https://github.com/michaelwoooo/DirWeave/releases).

| Edition | File for 1.4.4 | How to use it |
| --- | --- | --- |
| **Installer (recommended)** | `DirWeave-1.4.4-x64-Setup.exe` | Choose an empty local folder for your account. Repairs and upgrades reuse the installed path. |
| **Portable** | `DirWeave-1.4.4-x64-Portable.exe` | Run it in its own writable folder. Take the adjacent `DirWeave.data` folder with you when moving it. |

The two editions store settings separately. Windows File Explorer remains the default unless you opt in.

## Using the Classic layout

- **Panes:** Press `F10` to switch between one and two panes. In dual-pane mode, `Alt`-click a folder in the tree to open it on the opposite side.
- **Visual cues:** The active pane has a white background and a blue (left) or brown (right) path bar. Dark green marks changes in the last 30 minutes and light green marks earlier changes today.
- **F9 → Colors and Styles:** Customize tree, tabs, panes, lists, highlights, dark mode, ordered color filters, fonts and templates. Change or disable time-based rules in Color Filters.
- **Whole-PC search:** When enabled, it prefers a running Everything 1.4-compatible index by default. Uncovered drives and systems without Everything use Arke’s native index. Upgrades keep your preference under Plugins → Plugin Manager. DirWeave never installs or starts Everything.
- **Folder sizes:** Right-click one or more local folders and choose **Calculate size** or **Recalculate folder size**. You can retry a timed-out scan without rebuilding the search index.
- **Filenames:** The Name column shows full filenames such as `manual.pdf` by default. Show or hide the separate Extension column independently.
- **Navigation:** Press `Ctrl+L` to enter a path, `Ctrl+J` to filter the current list, or `Ctrl+F` to search by scope, type, date or size.
- **Previews:** Hover for half a second to preview supported local text files, images or the first page of a PDF. Press Space for Quick Look and `Esc` to close it.
- **Layout:** Drag toolbar buttons in the layout editor. In Classic, press `F9` or `Ctrl+,` to search 30 configuration pages in eight groups, switch layouts or turn hover previews off.
- **Control Panel:** Choose Tools → Windows Control Panel or press `Ctrl+Shift+P` and search for Control Panel. For one-click access, enable its toolbar button in Edit layout.
- **Nested groups:** Right-click This PC to create a group, then right-click the group to add subgroups or folders. Home links to the same groups. Removing a group leaves its folders on disk.

## Quick menu (Alt+Q)

- **One-click and saved searches:** Find files modified today or in the last 30 minutes, executables, configuration files or files over 1 GB. Save a `Ctrl+F` search or `Ctrl+J` filter to reuse the conditions and scope, not a snapshot of results.
- **Mini Tree:** Show current, open and recently visited paths and their ancestors. Turn it off to restore the full tree. History is omitted when folder history is disabled.
- **Branch View:** Press `Alt+B` to list files from the current folder and all subfolders together, with their locations. Sort or filter with `Ctrl+J`. Press `Alt+B` again to exit. The scan is capped at 100,000 entries including directories and indicates truncation.
- **Paper folders:** Click + to name a collection. Drag in items or press `Ctrl+Shift+A` to add the selection. Copy, move or ZIP them together. Removing references leaves originals alone; moving files changes their location. For ZIP, separate items with the same name and choose a local destination outside the source folders.
- **Catalog:** Group shortcuts to folders, files, applications and searches below the sidebar. Click … to rename or reorder. Catalog entries and paper folders stay local and are not part of settings backups.

## Built-in Task Manager (Windows)

Open **Tools → Task Manager** in Classic or search the command palette. The native DirWeave window uses [Argus Core 0.9.2](https://github.com/Ray-lea/Argus/tree/v0.9.2/crates/argus-core) without replacing Windows Task Manager, installing a service or elevating automatically. Upstream supports Windows 10 22H2 and newer.

- Right-click one local file or folder to find processes using it, or an EXE to match running instances by full path. Protected processes and timeouts can limit results. Press `F5` to retry.
- Search with `Ctrl+F`, sort by column, or switch to the process tree. Double-click for command line and file signature. Right-click to inspect handles or open files, or reveal the program in either pane. Where per-process disk counters are unavailable, **I/O** includes network and device traffic.
- Performance shows the last 60 samples as charts or a table. Right-click the status bar to opt into system counters. Click the readings to open Task Manager.
- Ending a process or tree, toggling startup entries and controlling services require confirmation. Save work first. Only process instances in the confirmed snapshot are targeted.

## Plugins and dual-pane comparison

Both Windows releases include **WinMerge 2.16.60.2**. No additional installation or download is required. To change tools, open Plugins → Plugin Manager, select a tool, click **Set default**, then Apply. The built-in **DirWeave Text** compares two UTF-8 files in read-only mode and highlights added, removed and changed lines. For folder comparison, choose a ready **WinMerge** or **Beyond Compare** integration.

Press `Ctrl+Alt+D` to launch a comparison in its own window. Select one item per side to compare different names, one item to match by name, or nothing to compare the current folders. The Plugins menu also offers a folders-only command that ignores selections.

This page also controls the built-in Everything search plugin. Third-party [API v1 manifests](docs/plugins/example.json) support comparison tools only. Bind a trusted local EXE separately: it runs with your permissions. Everything and Beyond Compare are separate downloads. [Plugin guide (中文)](docs/plugins/README.md)

## Windows integration

Both editions support the Windows tray. Control the icon and background operation separately in F9 → Startup & Exit. Click the icon to restore a window. Right-click to open, create a new window, go to Settings or quit. Quit via the tray before manually upgrading or uninstalling.

In the **installed edition**, go to F9 → Shell Integration to choose whether DirWeave opens folders, the desktop **This PC** icon or `Win+E`. Double-clicking **This PC** opens DirWeave Home and respects single-window mode. **This PC** and `Win+E` have separate switches; either enables folder handling and background operation. Some Windows taskbar shortcuts still open Explorer directly. Sign-in startup is available in F9 → Startup & Exit and opens no window. These options apply to the current account and are off by default, including after an upgrade from builds that saved inactive choices.

The **portable edition** does not register those features. To move an installation, quit via the tray, uninstall and reinstall in a different directory. Uninstall restores folder handling and removes the app’s login shortcut while retaining your profile.

The external preview command is triggered by Space, not hover. The selection-change message only applies to preview tools using a named pipe. Include `{op}` in the external copy command to also hand off moves.

## Updates

Starting with **1.0.0**, DirWeave checks this repository for stable releases about once an hour. It downloads the matching edition, verifies SHA-256 and Minisign signatures, and waits for file operations to finish before restarting or applying the update on normal exit. Check manually or disable automatic updates under **F9 → Features → Check for updates**.

**Beta 1 and V6.6** require a one-time manual upgrade. Close DirWeave, then run the installer or replace the portable executable. Keep your data folder.

## Credits and license

**Mr.聽風** maintains DirWeave as an independent fork of [Arke 0.14.0](https://github.com/Koimsurai/Arke/tree/5336b7c2c0c8b4e9ecea9019e949df6c61feb747), built with Rust and GPUI. Thanks to Koimsurai and the Arke community. The Classic layout takes inspiration from XYplorer.

[Update verification key](installer/dirweave.pub) · [Copyright and modifications](NOTICE) · [AGPL-3.0-only](LICENSE) · [Third-party notices](THIRD_PARTY_NOTICES.md) · [Dependency licenses](THIRD_PARTY_LICENSES.md)
