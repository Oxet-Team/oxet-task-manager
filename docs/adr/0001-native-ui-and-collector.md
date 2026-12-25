# ADR 0001: Native UI with WGPUI and an isolated Windows collector

- **Status:** Superseded by ADR 0002 for the UI framework; collector/domain decisions remain accepted
- **Date:** 2026-12-20
- **App:** Oxet Task Manager

## Context

Oxet Task Manager is the first app in a planned native Windows suite. The suite must avoid webviews and embedded runtimes, keep resource usage low, and eventually support shell-level products such as a taskbar replacement.

Two decisions are required early:

1. Which Rust UI framework owns the visible window.
2. How Windows process and system data reach the UI without coupling domain logic to Win32 or the UI framework.

Candidates considered for the UI were GPUI (Zed) and WGPUI (community fork of GPUI-CE 0.3.3 with a unified wgpu + winit backend). GPUI has production usage and Windows UI Automation adapters, but is pre-1.0 and changes with Zed's needs. WGPUI commits to avoiding API breakage, includes a component kit, and is used in production/pre-production apps according to its maintainer, but is younger, has a small maintainer base, and is still completing AccessKit validation.

## Decision

### 1. Use WGPUI, pinned and wrapped

- Pin `wgpui = "=0.4.1"` until the next reviewed version.
- Only `tm-ui` may import `wgpui`. Application code depends on `tm-ui`'s API and `tm-core` types, not WGPUI types.
- Do not use WGPUI Kit components until individually evaluated; the initial dashboard uses core WGPUI and a virtualized list.
- Keep the option to replace `tm-ui` internally with GPUI if WGPUI fails the review gate.

### 2. Isolate Windows data collection

- `tm-win` owns all Win32 calls for this app stage.
- `tm-core` owns process identity, rate calculations, filtering/sorting, and formatting; it has no Windows or UI dependencies.
- `tm-app` composes the crates and owns the sampler thread and CLI.

### 3. M0 collector uses documented APIs

M0 enumerates processes with `CreateToolhelp32Snapshot`, then opens each process with `PROCESS_QUERY_LIMITED_INFORMATION` to call `GetProcessTimes` and `GetProcessMemoryInfo`. This is a baseline for correctness and measurement. If the sampler costs too much or misses too many protected processes, replace it behind the same interface with bulk `NtQuerySystemInformation(SystemProcessInformation)` sampling and parity tests.

**Later:** done. More than half of all processes cannot be opened by a normal user, and their CPU, RAM and disk use showed as zero or empty.

## M0 baseline note

The first release build measured 221.7 MB working set and 377.5 MB private bytes at idle, against a 50 MB memory target. This is recorded in `docs/measurements/m0-baseline.md`. The framework gate below is still open; memory attribution must happen before additional UI screens are built.

## Review gate

WGPUI remains the selected UI framework only if, by the two-week review checkpoint:

- Windows UI Automation works through WGPUI's AccessKit integration and passes our checks (names, roles, focus, keyboard activation) with a Narrator smoke test.
- A two-sample collector + 2,000-row virtual table meets the agreed startup, memory, idle CPU, and GPU budgets on the low-end reference machine and in a VM/RDP session.
- No blocking framework defects or unexplained API churn appear during M0/M1.

If the gate fails, revisit the UI choice while keeping `tm-app`, `tm-core`, and `tm-win` intact.

## Consequences

- No webview, JavaScript runtime, or async runtime enters the dependency graph.
- WGPUI's ecosystem risk is contained to `tm-ui`.
- Process CPU and working-set numbers are our own definitions; labels must not imply exact Windows Task Manager parity.
- The M0 per-process collection model is expected to be replaced by a bulk sampler after measurement.

## Non-goals for V1

Per-process network/GPU accounting, services/startup/users tabs, elevated helpers, shell/taskbar integration, plugin systems, and cloud accounts.
