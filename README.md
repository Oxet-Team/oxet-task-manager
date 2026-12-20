# Oxet Task Manager

A fast, native Windows process monitor built in Rust with [WGPUI](https://github.com/ks-kelleher/wgpui) and Win32.

> Status: **M0 preview** — working native collector and read-only process dashboard. Private repository until launch.

## Non-negotiables

- **No webview, browser engine, or embedded language runtime.** Every Oxet app is a native Rust binary.
- **WGPUI for visible app windows only.** Windows integration stays in native Win32 code.
- **Low resource use is a feature.** No async runtime, no busy redraw loop, no background process after exit, no telemetry.
- **One app = one repository = one folder.** Shared libraries are extracted into their own repositories only after their interfaces are proven.

## What works in M0

- Native WGPUI window with a light/dark palette that follows Windows.
- System summary: CPU %, physical memory, commit charge, process/thread/handle counts.
- Virtualized process table with name, PID, CPU %, working set, and private commit.
- Clickable column headers for sorting; the table updates once per second.
- Native Win32 collector using `CreateToolhelp32Snapshot`, `GetSystemTimes`, `GlobalMemoryStatusEx`, `GetPerformanceInfo`, `GetProcessTimes`, and `GetProcessMemoryInfo`.
- Headless collector check: `oxet-task-manager --dump`.

### Not in M0 yet

- Search and filtering, keyboard navigation, context menu, icons
- Ending tasks and safety confirmations
- Performance history graphs and a dedicated Performance page
- Settings, single-instance behavior, local logging, crash handling
- Accessibility wiring and Narrator/UI Automation validation (tracking WGPUI AccessKit support)
- Installer, signing, auto-updates, and custom titlebar
- Per-process disk, network, and GPU usage
- Bulk `NtQuerySystemInformation` sampling (the M0 collector opens processes individually so we can benchmark it first)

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

## Metric labels are honest

Windows Task Manager's "Memory" column is active private working set. M0 shows **working set** and **private commit** from `GetProcessMemoryInfo`; these are different counters and should not be compared as if they were identical. Matching Task Manager's exact counter definition is a later task.

`GetProcessTimes` and `GetProcessMemoryInfo` are queried per process in M0, so protected processes are listed with zero counters when they cannot be opened. Bulk collection via `NtQuerySystemInformation` is planned once the UI and baselines exist.

## Initial resource targets

> **M0 baseline warning:** the first release build measured **221.7 MB working set / 377.5 MB private bytes** with the window open at idle, versus the 50 MB target. Idle CPU was 0.27% normalized across 8 logical processors (2.19% of one core). See [`docs/measurements/m0-baseline.md`](docs/measurements/m0-baseline.md). The WGPUI review gate is not passed; memory attribution and collector optimization come before more UI work.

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
- **M1 — Vertical slice:** search, icons, summary graphs, safe end-task flow, pause when minimized.
- **M2 — V1 feature complete:** Performance page, settings, accessibility gate (WGPUI AccessKit + Windows UI Automation/Narrator), accuracy tests.
- **M3 — Beta:** hardening, soak tests, installer, signing, update manifest, docs.

See [`docs/adr/0001-native-ui-and-collector.md`](docs/adr/0001-native-ui-and-collector.md) for the architecture decision.

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT License](LICENSE-MIT) at your option.
