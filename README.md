# Oxet Task Manager

A fast, native Windows process monitor built in Rust with [WGPUI](https://github.com/ks-kelleher/wgpui) and Win32.

> Status: **M0/M1 preview** — native WGPUI process table with live CPU, memory, disk, network, and GPU columns. Read-only; private repository until launch.

## Non-negotiables

- **No webview, browser engine, or embedded language runtime.** Every Oxet app is a native Rust binary.
- **WGPUI for visible app windows only.** Windows integration stays in native Win32 code.
- **Low resource use is a feature.** No async runtime, no busy redraw loop, no background process after exit, no telemetry.
- **One app = one repository = one folder.** Shared libraries are extracted into their own repositories only after their interfaces are proven.

## What works now

- Native WGPUI window with a light/dark palette that follows Windows.
- Dense, virtualized process table modeled on modern Task Manager:
  - **Name**, **Status** (`Efficiency mode` when Windows EcoQoS is active), **Publisher**
  - **CPU %** with total CPU percentage in the column header
  - **Memory** (working set) with total memory percentage in the header
  - **Disk** throughput with system disk-active percentage in the header
  - **Network** Mbps with busiest-adapter link percentage in the header
  - **GPU %** with overall GPU percentage in the header
- Clickable column headers for sorting; the table updates once per second.
- No title banner, summary cards, or footer chrome — the toolbar and table fill the window.
- **Processes toolbar:** title, search box (`name`, `publisher`, or PID), and **Run new task**, **End task**, **Efficiency mode** actions.
- **Grouped categories:** `Apps (N)`, `Background processes (N)`, and `Windows processes (N)` sections. Same-name children (for example Firefox helpers) and helpers launched by a windowed app (for example Discord helpers) collapse under their app row with an aggregate resource row; child rows indent underneath. Children of Explorer are deliberately not absorbed into Explorer.
- **Selection and expansion:** click a row to select it, click the chevron to expand/collapse a group, or right-click a row for the context menu.
- **Context menu:** Expand/Collapse, End task, Efficiency mode / Turn off efficiency mode, Open file location, and Copy details.
- **End task flow:** confirmation dialog; revalidates PID + creation time before terminating; blocks PID 0/4, self, and processes Windows marks critical; reports access-denied errors without auto-elevating.
- **Run new task dialog:** type a program, folder, document, or URL; Windows resolves and launches it through the shell. Escape/Enter/Backspace and text input work in the dialog and search box.
- **Efficiency mode toggle:** uses `SetProcessInformation(ProcessPowerThrottling)`; group rows apply it to every process in the group. Native action results and errors appear in a dismissible toast.
- Collectors:
  - Toolhelp + per-process handles for CPU, memory, I/O, and image path
  - `GetProcessInformation(ProcessPowerThrottling)` for Efficiency Mode
  - Executable version resources (`CompanyName`) for Publisher, cached per process/path
  - PDH counters for system disk, network link utilization, overall GPU, and per-PID GPU
  - `GetProcessIoCounters` deltas for per-process disk throughput
  - ETW `Microsoft-Windows-Kernel-Network` real-time session for per-process network bytes
- Headless collector check: `oxet-task-manager --dump`.

### Per-process network needs elevation

Windows requires Administrator or Performance Log Users membership to start a real-time ETW session. When Oxet Task Manager is not elevated, the Network **header** percentage still works through PDH, but per-process Network cells show `—`. The ETW monitor starts automatically when the process is elevated; an explicit elevation/helper flow is not built yet.

### Not yet

- Icons, keyboard navigation/accelerators, multi-select, and "Go to details"/Properties
- Performance history graphs and a dedicated Performance page
- Persisted settings, single-instance behavior, local log files, crash handling
- Accessibility wiring and Narrator/UI Automation validation (tracking WGPUI AccessKit support)
- Installer, signing, auto-updates, and custom titlebar
- Bulk `NtQuerySystemInformation` sampling (the current collector opens processes individually)
- Rich search input behavior (selection, clipboard paste, IME composition); basic typing/backspace/space/escape work
- Grouping is heuristic (same image name + windowed-app helpers), not Windows' exact AppUserModelID grouping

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

## Workspace

```text
oxet-task-manager/
├─ crates/
│  ├─ tm-core/      # pure domain model, rate math, sorting/filtering, formatting
│  ├─ tm-win/       # Windows data collection (the only crate with Win32 FFI)
│  ├─ tm-ui/        # the only crate allowed to import wgpui
│  └─ tm-app/       # executable, sampler thread, CLI modes
├─ docs/adr/        # architecture decisions
└─ .github/         # CI
```

Data flow:

```text
tm-win collector → tm-core RateTracker → bounded snapshot channel → tm-ui → WGPUI window
```

- The UI thread never calls Win32 process APIs.
- The sampler thread produces snapshots once per second.
- `RateTracker` keys processes by `(PID, creation_time)`, so PID reuse cannot inherit CPU history.
- Process CPU is normalized across all logical processors (`delta_process / delta_system_capacity`).

## Metric definitions

These are our own clearly stated definitions, not exact Windows Task Manager parity:

- **CPU:** per-process CPU time delta divided by total system CPU capacity delta across all logical processors; header is system busy percentage.
- **Memory:** working set from `GetProcessMemoryInfo`; header is `(physical total - available) / physical total`. Windows Task Manager's "Memory" is active private working set, which is a different counter.
- **Disk:** per-process bytes read plus written per second (`GetProcessIoCounters` deltas). Header is `\PhysicalDisk(_Total)\% Disk Time` via PDH, capped at 100%.
- **Network:** per-process TCP/UDP payload bytes from ETW (`Microsoft-Windows-Kernel-Network` events 10/11/26/27/42/43/58/59), excluding loopback, converted to Mbps. Header is the busiest adapter's link utilization from PDH (`Bytes Total/sec` vs `Current Bandwidth`).
- **GPU:** per-process sum of `\GPU Engine(*)\Utilization Percentage` across engines for its PID, capped at 100%. Header is the busiest engine's summed utilization, capped at 100%. Missing counters show `—`.
- **Efficiency mode:** `ProcessPowerThrottling` state has `PROCESS_POWER_THROTTLING_EXECUTION_SPEED`; blank otherwise.
- **Publisher:** `CompanyName` from the executable's version resource; `—` when unavailable or access is denied.

Processes that cannot be opened are still listed, with zero counters and no publisher. CPU sampling currently opens each process every second; bulk collection via `NtQuerySystemInformation` is a planned optimization.

## Initial resource targets

> **Baseline warning:** the latest release build (full table + new collectors) measured **205.3 MB working set / 381.1 MB private bytes** at idle, versus the 50 MB target. Idle CPU was 0.35% normalized across 8 logical processors (2.81% of one core). The earlier M0 build measured 221.7 MB / 377.5 MB. See [`docs/measurements/m0-baseline.md`](docs/measurements/m0-baseline.md). The WGPUI review gate is not passed; memory attribution and collector optimization remain required.

These targets are calibrated after the first measurements and are enforced during M2/M3 hardening.

| Metric | Target |
|---|---|
| Time to interactive | ≤200 ms warm, ≤500 ms cold |
| Idle CPU, visible and unfocused | <0.5% |
| Idle CPU, minimized | ~0%; sampling paused (M1) |
| Private working set, idle | ≤50 MB target |
| GPU activity between updates | No continuous redraw loop |
| Background processes after exit | Zero |
| Process list | 1,500+ rows, smooth scrolling and sorting |

## Roadmap

- **M0 — Foundation:** repo, CI, WGPUI window, collector, process table, baseline metrics.
- **M1 — Vertical slice:** table with full metric columns, categories/groups, selection, search, toolbar actions, context menu, safe end-task flow, and Efficiency mode toggle (done); icons, explicit elevation flow for network, pause when minimized.
- **M2 — V1 feature complete:** settings, accessibility gate (WGPUI AccessKit + Windows UI Automation/Narrator), accuracy tests, memory attribution and resource optimization.
- **M3 — Beta:** hardening, soak tests, installer, signing, update manifest, docs.

See [`docs/adr/0001-native-ui-and-collector.md`](docs/adr/0001-native-ui-and-collector.md) for the architecture decision.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT License](LICENSE-MIT) at your option.
