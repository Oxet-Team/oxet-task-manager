# Oxet Task Manager

A fast Windows process monitor built in Rust with a GPUI interface and native Win32 collectors.

> Status: **public preview** — GPUI process table with live CPU, RAM, disk, network, and GPU columns, grouped categories, search, custom dark context menu and dialogs, keyboard navigation, and process actions.

## Non-negotiables

- **No webview, browser engine, or embedded language runtime.** Every Oxet app is a native Rust binary using GPUI for GPU-rendered UI.
- **GPUI for visible windows.** The UI uses custom-drawn GPUI primitives and the Win32 collector/action worker stays native. Chosen in ADR 0003 after four parity spikes: GPUI and native Win32 passed the ≤50 MB private working set gate; Slint and egui failed.
- **Low resource use is a feature.** No busy redraw loop, nothing left running after exit (the optional network helper stops within 10 seconds), no telemetry. Current release baseline: **~28 MB private working set** in Full and ~24 MB in Simple and Gaming, about 32 threads, 17 MB executable — under the 50 MB private working set ceiling. See [the measurements](docs/measurements/customize-everything.md).
- **Dark, Task Manager-style presentation:** custom rounded header with total `%` above each metric label, grouped sections, blue heatmap metric cells, process icons, green Efficiency mode text, custom dark menus/dialogs, and success/error toasts.
- **One app = one repository = one folder.** Shared libraries are extracted into their own repositories only after their interfaces are proven.

## What works now

- GPUI 0.3 window (`tm-ui`) with live collector snapshots and a separate native action worker thread.
- **Tabs:** Processes, Performance, Details, and Services, on the left, right, top or bottom of the window, with icons, text or both (a side bar shows only icons in narrow windows; Ctrl+1 / Ctrl+2 / Ctrl+3 / Ctrl+4 switch views). Settings opens from the gear or Ctrl+, and is not a tab.
- **Layouts:** several named layouts, starting with **Full**, **Simple** and **Gaming**. Each one has its own tabs and their position, and its own columns, toolbars, menus and Performance page. The switcher sits in the sidebar, next to the page title, or as tabs along the top (**Settings > Layouts**).
- **Customize mode (Ctrl+E):** change any page in place. Drag parts to move them, press **×** to remove them, and press the **+** in the same area to bring them back. Undo covers every change until you press **Done**. No task can be ended and no service changed while customizing.
  - Without Customize mode: right-click a tab, toolbar, column, graph or device to hide it, or to add something hidden right there.
  - **Processes, Details and Services:** columns, toolbar, and the right-click menus of Processes and Details.
  - **Performance:** which devices are listed and in what order, where the list is, and the sections, graphs and numbers of each kind of device. One disk, network adapter or GPU can have its own setup.
  - **Settings > Hidden parts** lists everything the current layout hides, with a search and a way back for each part.
  - By keyboard: Tab moves between parts, arrow keys move the selected part, Delete removes it, Enter on a **+** adds, Ctrl+Z undoes, Esc finishes.
  - Settings, one tab, and one of Name, Process name or PID always stay.
- **Your own commands:** add your own programs to the right-click menus and toolbars of Processes and Details, with **+ > New command…** or in **Settings > Your commands**. Options can use `{pid}`, `{name}`, `{path}` and `{folder}` of the selected process, and a preview shows exactly what will run.
  - Commands run with normal rights, even when Oxet runs as administrator. Windows allows them at most 1,023 characters then. One marked **Run as administrator** always shows the full command and asks.
  - Batch files and shells such as PowerShell can only use `{pid}`, because a program could pick a name that a shell would run.
- **AI tools, if you want them:** connect a tool you already use, such as OpenCode, Claude Code or DeepSeek Harness, and tell it how Oxet should look. See [below](#ai-tools).
- **Small windows:** toolbar buttons show only their icon, so the search box keeps its place. Point at an icon for its name.
- **Less shown, less collected:** Oxet only collects per-process network and GPU use, private RAM, services and Details fields when the current layout shows them.
- **Performance tab:** flat Task Manager-style layout with continuous 60-sample line/area graphs (60 seconds at the default `1s` refresh) and a dynamic resource list covering every physical disk, active network adapter, and hardware GPU plus CPU and RAM.
  - Each resource has its own tab: **CPU** (speed, base speed, sockets/cores/logical processors, virtualization, uptime, per-core graphs), **RAM** (usage graph, composition bar, cached/modified/standby/commit stats), **Disk N** (active-time + read/write graphs, model, type such as `SSD (NVMe)` / `HDD (SATA)`, letters, capacity, free space), **Network** (auto-scaled throughput graph, send/receive subgraphs, link speed, adapter description, status), **GPU N** (utilization + dedicated/shared RAM graphs, adapter name, driver version).
  - Default network list mirrors Task Manager (active Ethernet/Wi-Fi adapters such as Realtek and VMware VMnet); **Show all adapters** in the header reveals disconnected/tunnel/virtual adapters (Wi-Fi, Bluetooth, Tailscale, Hyper-V, Wi-Fi Direct).
  - **Tab view / View all** toggle with adaptive flat grid; vertical list with mini sparklines on wide windows, horizontal tab strip when compact.
  - Selected resource, View all mode, and Show all adapters persist. Keyboard: `[`/`]`, Up/Down, number keys, `V`, `A`, Pause/Resume.
- **Details tab:** flat sortable/searchable process table with Name, PID, Status, User name, CPU, RAM, Commit size, Paged pool, NP pool, Priority, CPU time, Threads, Handles, Platform, Architecture, Start time, Path, and Command line. Right-click actions reuse End task, End process tree, Efficiency mode, Details, Open file location, and Copy details. Protected processes show `-` for unavailable fields.
- **Services tab:** SCM service table with Name, PID, Description, Status, and Group, live state polling, search, **Start**, **Stop**, **Restart**, and **Open Services**. Stop/Restart confirm first; access-denied errors are reported without auto-elevation or force-stopping dependencies.
- **Logo in your color:** the logo in the app, on the window and taskbar, and on your own Start menu, desktop and taskbar shortcuts follows the Windows accent color. The program file and shared shortcuts keep the Oxet color, and an icon you chose yourself is never changed.
- **Settings:** flat rows opened from the gear. Includes **Theme** (Dark / Light / System, following Windows appearance), layouts, hidden parts, the switch for network use per app, restarting as administrator, Windows Task Manager replacement, refresh interval (`1s` / `2s` / `5s`), confirm-before-ending tasks, restore last page/window, reset layout, reset all settings, and About.
- Dense, virtualized process table modeled on modern Task Manager:
  - **Name** (the software's own description), **Process name**, **PID** and **Command line**. End-task confirmations always show the real process name and PID.
  - **Status** (`Efficiency mode` when Windows EcoQoS is active), **Publisher**
  - **CPU %** with total CPU percentage in the column header
  - **RAM** (private working set) with total RAM percentage in the header, and **RAM (full)** for the full working set
  - **Disk** throughput with system disk-active percentage in the header
  - **Network** Mbps with busiest-adapter link percentage in the header
  - **GPU %** with overall GPU percentage in the header
- Clickable column headers for sorting; the table updates at the selected refresh interval (`1s` / `2s` / `5s`, default `1s`). Tables scroll vertically with the wheel, and horizontally with `Shift`+wheel or a horizontal trackpad gesture; vertical and horizontal scrolling never move together.
- No title banner, summary cards, or footer chrome — the toolbar and table fill the window.
- **Processes toolbar:** title, search box (`name`, `publisher`, or PID, with clear button), **Run new task**, **End task**, **Efficiency mode**, and **Pause/Resume** actions.
- **Keyboard:** Arrow keys select rows (Home/End/PageUp/PageDown jump), Enter expands a group, Delete opens End task, Ctrl+F focuses search, Ctrl+C copies selected details, Escape clears or closes.
- **Persistence:** window size/position/maximized state, sort column/direction, column widths, view, theme, settings, Performance resource/layout, and Details sorting restore from `%LOCALAPPDATA%\Oxet\Task Manager\ui-state.json`. Each layout is saved in its own file in the `layouts` folder beside it, and your own commands in `commands.json`. Second instances focus the running window; saved windows restore on their previous monitor.
- **Grouped categories:** `Apps (N)`, `Background processes (N)`, and `Windows processes (N)` sections. Packaged apps group processes that share an AppUserModelID under the app row; classic apps group same-executable-name descendants only. Different-name helpers stay separate `Background processes` or `Windows processes` rows; child rows indent underneath and the group row shows an aggregate. Children of Explorer are deliberately not absorbed into Explorer.
- **Selection and expansion:** click a row to select it; click the `▾`/`▸` area (or double-click / press Space/Enter on a group row) to expand or collapse it. Category headers are not selectable.
- **Context menu:** custom menu, by default with Expand/Collapse, End task, End process tree, Efficiency mode / Turn off efficiency mode, Details, Open file location, and Copy details. Actions resolve the target by PID + creation time, never by row index.
- **End task flow:** custom dark confirmation dialog; revalidates PID + creation time before terminating; blocks PID 0/4, self, and processes Windows marks critical; reports access-denied errors without auto-elevating. End process tree includes descendants found in the live snapshot, and only those that Windows confirms started after their parent.
- **Details dialog:** name, PID, publisher, status, CPU, private working set, working set, private commit, disk, network, GPU, start time, and path, with Copy details.
- **Run new task:** custom dark dialog with optional UAC elevation (`runas`) and Enter/Escape handling.
- **Efficiency mode toggle:** uses `SetProcessInformation(ProcessPowerThrottling)`; group rows apply it to every process in the group. Action results appear in auto-hiding toasts.
- Collectors:
  - One system-wide process list (`NtQuerySystemInformation`) for CPU, memory, I/O, threads and handles, and per-process handles for the image path
  - `GetProcessInformation(ProcessPowerThrottling)` for Efficiency Mode
  - Executable version resources (`CompanyName`) for Publisher, cached per process/path
  - PDH counters for system disk, network link utilization, overall GPU, and per-PID GPU
  - `GetProcessIoCounters` deltas for per-process disk throughput
  - ETW system TCP/IP network events for per-process network bytes
- Headless collector check: `oxet-task-manager --dump`.

### Per-process network access

Windows only gives administrators the system TCP/IP trace that shows network use per process. Oxet uses a small service for it, so you approve it once and Oxet itself stays a normal app. The Network **header** percentage always works.

Turn it on with **Network: activate** in the Processes toolbar, or in **Settings > Integration > Network use per app**. The installer sets up the service. The portable version asks for an administrator once, the first time you turn it on. If the service is set up, or Oxet runs as administrator, it is on from the start. You can turn it off at any time, and your choice is remembered.

The service (`OxetNetworkHelper`) only counts bytes per process. It starts when Oxet needs it, stops 10 seconds after Oxet closes or stops showing Network, and is removed when you uninstall Oxet or choose **Remove helper**. While it runs, any signed-in user of the PC can read those counts. See [ADR 0004](docs/adr/0004-network-helper.md).

### AI tools

Oxet comes with no AI. If you already use an AI tool that supports MCP, it can customize Oxet for you.

1. Turn on **Settings > AI tools > Let AI tools customize Oxet**. It is off by default, and while it is off nothing listens.
2. Pick your tool there and copy the setup step.
3. Ask it, for example: "Make an Oxet layout for gaming with only CPU, GPU and RAM."

A tool can read and change layouts and the theme. It cannot end apps, control services, run commands, delete layouts or see what is running, and it sees your disks only as "Disk 0". Every change shows a notice with **Undo**, and **Restore layouts** brings back how things were before the tool started. It can suggest a command for your menu, which does nothing until you have seen it in full and approved it. Nothing is opened to the network. See [ADR 0005](docs/adr/0005-ai-tools.md).

### Replace Windows Task Manager

**Settings → Integration → Replace Windows Task Manager** sets the standard `Image File Execution Options\taskmgr.exe` `Debugger` redirect to Oxet. It requires one UAC approval and is off by default. Oxet refuses to overwrite or remove a debugger installed by another app, and restores Windows Task Manager when turned off. The redirect covers `taskmgr.exe` launches such as `Ctrl+Shift+Esc`; it cannot replace the secure `Ctrl+Alt+Del` screen controls.

### Not yet

- Multi-select in processes/Details; Startup apps, Users, and App history pages
- Explicit Narrator/UI Automation validation pass
- Code signing and auto-updates
- Bulk `NtQuerySystemInformation` sampling (the current collector opens processes individually)
- Grouping is best-effort: packaged apps group by shared AppUserModelID, and classic apps group same-executable-name descendants. Different-name helpers stay separate, and grouping may still differ from Windows Task Manager

## Install

Download release assets from [GitHub Releases](https://github.com/Oxet-Team/oxet-task-manager/releases):

- `OxetTaskManager-Setup-<version>-x64.exe` — per-machine installer (recommended). Installs under `Program Files`, adds a Start menu shortcut and an optional desktop shortcut, can set up the network helper, and requires one UAC approval.
- `OxetTaskManager-<version>-x64-portable.zip` — portable executable, the network helper, README, and license files. Keep the two programs in the same folder. Extract and run `oxet-task-manager.exe`.
- `SHA256SUMS.txt` — SHA-256 checksums for the release assets.

Upgrades replace the installed files and preserve settings in `%LOCALAPPDATA%\Oxet\Task Manager`. The uninstaller restores Oxet's `taskmgr.exe` redirect only if it still points at the installed Oxet executable. It also removes the shortcuts Oxet made for the Windows user who uninstalls; other users of the PC delete theirs themselves. User settings are kept on uninstall; delete `%LOCALAPPDATA%\Oxet\Task Manager` manually to remove them.

Release builds are currently unsigned, so Windows SmartScreen may warn about downloaded binaries. Download releases only from the official repository and verify `SHA256SUMS.txt`.

## Build and run

Requirements:

- Windows 10/11 x64
- Rust `1.100.1` (installed automatically by `rustup` from `rust-toolchain.toml`)
- Visual Studio Build Tools with the **Desktop development with C++** workload (MSVC linker and Windows SDK)

```powershell
cargo run --bin oxet-task-manager
cargo run --bin oxet-task-manager -- --dump
cargo run --bin oxet-task-manager -- --help
```

Checks:

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Build the installer and portable zip locally (requires Inno Setup 6):

```powershell
pwsh ./scripts/package.ps1
```

Outputs are written to `dist/`. Pushing a `v*` tag that matches the workspace version runs `.github/workflows/release.yml` and publishes a GitHub Release. Running the Release workflow manually from a branch builds and uploads the same assets as workflow artifacts without publishing a release; a manual dispatch from a release tag publishes the release.

## Workspace

```text
oxet-task-manager/
├─ crates/
│  ├─ tm-core/      # pure domain model, rate math, sorting/filtering, formatting
│  ├─ tm-mcp/       # Connection for AI tools, and the MCP messages
│  ├─ tm-net/       # Network bytes per process, and the helper service that counts them
│  ├─ tm-win/       # Windows data collection and action worker
│  ├─ tm-ui/        # GPUI table, dialogs, menus, icons and keyboard UI
│  └─ tm-app/       # executable, sampler thread, CLI modes
├─ installer/       # Inno Setup installer definition
├─ scripts/         # release packaging script
├─ docs/adr/        # architecture decisions
└─ .github/         # CI and release workflows
```

Data flow:

```text
tm-win collector → tm-core RateTracker → bounded snapshot channel → tm-ui → GPUI window
```

- The UI thread never calls Win32 process APIs.
- The sampler thread produces snapshots at the selected refresh interval (default once per second).
- `RateTracker` keys processes by `(PID, creation_time)`, so PID reuse cannot inherit CPU history.
- Process CPU is normalized across all logical processors (`delta_process / delta_system_capacity`).

## Metric definitions

These are our own clearly stated definitions, not exact Windows Task Manager parity:

- **CPU:** per-process CPU time delta divided by total system CPU capacity delta across all logical processors; header is system busy percentage.
- **RAM:** private working set from PDH (`\Process(*)\Working Set - Private` mapped by `ID Process`), matching Windows Task Manager's Memory column. The header is `(physical total - available) / physical total`. Full working set and private commit remain available in `Copy details`. If PDH cannot supply a process's private working set, it falls back to `GetProcessMemoryInfo` working set.
- **Disk:** per-process bytes read plus written per second (deltas from the process list). Header is `\PhysicalDisk(_Total)\% Disk Time` via PDH, capped at 100%.
- **Network:** per-process TCP/UDP payload bytes from ETW system TCP/IP events, read by the network helper, excluding loopback, converted to Mbps. Header is the busiest adapter's link utilization from PDH (`Bytes Total/sec` vs `Current Bandwidth`).
- **GPU:** per-process sum of `\GPU Engine(*)\Utilization Percentage` across engines for its PID, capped at 100%. Header is the busiest engine's summed utilization, capped at 100%. Missing counters show `—`.
- **Efficiency mode:** `ProcessPowerThrottling` state has `PROCESS_POWER_THROTTLING_EXECUTION_SPEED`; blank otherwise.
- **Publisher:** `CompanyName` from the executable's version resource; `—` when unavailable or access is denied.

CPU, RAM, disk, threads and handles come from one list Windows keeps for every process, so they are also right for protected processes and those of other users. Their path, icon and publisher are known too. Only the command line, user name, priority and architecture need access to the process.

## Initial resource targets

> **GPUI UI baseline:** the full-feature GPUI release build measured **~25 MB private working set / ~70 MB working set**, 35–36 threads, ~650 handles, and a **13 MB** executable, under the 50 MB private working set gate. Native Win32 reached ~10 MB private working set; Slint (57.2 MB) and egui (95.5 MB) failed the gate. See [`docs/measurements/stack-decision.md`](docs/measurements/stack-decision.md) and [`docs/adr/0003-gpui-ui.md`](docs/adr/0003-gpui-ui.md). Idle CPU and VM/RDP/low-end hardware measurements are still pending.

These targets are calibrated after the first measurements and are enforced during M2/M3 hardening.

| Metric | Target |
|---|---|
| Time to interactive | ≤200 ms warm, ≤500 ms cold |
| Idle CPU, visible and unfocused | <0.5% |
| Idle CPU, minimized | ~0%; sampling paused (M1) |
| Private working set, idle | ≤50 MB target |
| GPU activity between updates | No continuous redraw loop |
| Background processes after exit | Zero, at most 10 seconds after closing if the network helper is on |
| Process list | 1,500+ rows, smooth scrolling and sorting |

## Roadmap

- **M0 — Foundation (done):** repo, CI, GPUI 0.3 window, collector, process table, baseline metrics.
- **M1 — Vertical slice (in progress):** table with full metric columns, categories/groups, selection, search, toolbar actions, context menu, safe end-task flow, Efficiency mode toggle, icons, and network use per app (done); pause when minimized remains.
- **M2 — V1 feature complete (in progress):** settings and private-working-set Memory column (done); accuracy tests, UIA/Narrator validation passes, and idle CPU/VM/low-end hardware baselines remain.
- **M3 — Beta (in progress):** installer and docs (done); hardening, soak tests, signing, and update manifest remain.

See [`docs/adr/0003-gpui-ui.md`](docs/adr/0003-gpui-ui.md) for the current architecture decision.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT License](LICENSE-MIT) at your option.
