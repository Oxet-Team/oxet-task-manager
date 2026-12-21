# UI stack decision

- **Date:** 2026-12-22
- **Machine:** Windows 11 IoT Enterprise LTSC, build 26100, AMD Ryzen 5 3400G (4 cores / 8 logical processors), 16 GB RAM
- **Measurement:** release builds, live process snapshot with full Processes parity, private working set from `Win32_PerfRawData_PerfProc_Process.WorkingSetPrivate`, sampled 7–8 seconds after launch.

## Results

| Variant | Private WS idle | Private WS interacting | Working set | Threads | Handles | Exe | ≤50 MB gate |
|---|---:|---:|---:|---:|---:|---:|---|
| Native Win32 | 9.6–10.5 MB | 10.1–10.5 MB | 35.6–36.6 MB | 10–13 | 407–411 | 1.71 MB | Pass |
| GPUI 0.3.0 | 21.3–26.2 MB | 21.3–25.0 MB | 69.2–71.2 MB | 35–36 | 650–673 | 12.99 MB | Pass |
| Slint 1.19.1 | 57.2 MB | not measured | 100.1 MB | 19 | 560 | 16.59 MB | Fail |
| egui 0.38.1 (eframe glow) | 95.5 MB | not measured | 141.4 MB | 20 | 486 | 8.22 MB | Fail |

The egui number was measured with a synthetic 600-row table only; parity work was skipped after it failed the gate. Slint and GPUI were measured with live collector data and the parity feature set.

## Feature parity tested on GPUI, Slint and Native

- Live data from `tm-win` collector via `tm_ui::run(snapshots, commands, results)`.
- Grouping by AUMID/same-name, categories, sorting, search with automatic group expansion.
- Eight columns, blue heatmap cells, 16x16 process icons, hover and selection.
- Resizable columns, compact layout below 1120 px, minimum 840x580.
- Toolbar actions: Run new task, End task, Efficiency mode.
- Custom dark context menu that stays open across snapshot updates.
- Custom dark Run new task and End task dialogs; Enter/Escape handling.
- Success/error notice toasts.
- Actions wired to the existing worker: RunNewTask, EndTask, SetEfficiencyMode, OpenFileLocation, clipboard copy.

## Decision

Use **GPUI 0.3.0 with custom-drawn GPUI primitives**. GPUI Kit was evaluated as a dependency but the parity UI uses base GPUI only, so the unused dependency was dropped.

Reasons:

1. Only native Win32 and GPUI pass the ≤50 MB private working set gate.
2. GPUI has the higher UI/UX ceiling: GPU rendering, declarative layout, clean DPI scaling and consistent custom dark controls.
3. Native remains the lightest option, but its UI polish is bound to GDI owner-draw and manual DPI scaling.

The native implementation remains in git history on `main` before the GPUI port. The egui, Slint and native-parity spike worktrees are removed after the GPUI port is verified in `main`.
