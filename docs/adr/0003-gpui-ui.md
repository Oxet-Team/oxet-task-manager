# ADR 0003: GPUI UI for Oxet Task Manager

- **Status:** Accepted
- **Date:** 2026-12-22
- **Supersedes:** ADR 0002's native Win32 UI decision (collector, action worker, and domain decisions remain)

## Context

After the native Win32 UI reached parity, four full-feature variants were built and measured with live collector data on the development desktop:

| Variant | Private WS idle | Working set | Threads | Handles | Exe | ≤50 MB gate |
|---|---:|---:|---:|---:|---:|---|
| Native Win32 | 9.6-10.5 MB | 36-37 MB | 10-13 | 411 | 1.71 MB | Pass |
| GPUI 0.3.0 | 21.3-26.2 MB | 69-72 MB | 35-36 | 650-673 | 12.99 MB | Pass |
| Slint 1.19.1 | 57.2 MB | 100.1 MB | 19 | 560 | 16.59 MB | Fail |
| egui 0.38.1 (eframe glow) | 95.5 MB | 141.4 MB | 20 | 486 | 8.22 MB | Fail |

Full details are in `docs/measurements/stack-decision.md`.

Native Win32 remains the lightest option, but its visual polish is constrained by GDI owner-drawing, manual DPI scaling, and native control theming. GPUI passes the hard memory gate with room to spare and offers GPU rendering, declarative layout, clean DPI scaling, and one consistent dark visual language across the table, menus, dialogs, and notices.

## Decision

- Use **GPUI 0.3.0 with custom-drawn GPUI primitives** in `tm-ui`.
- Do not depend on GPUI Kit; the parity UI and custom dark controls are built on base GPUI.
- Keep `tm-core`, `tm-win`, and the background sampler/action-worker architecture unchanged.
- Embed only the application icon via `embed-resource`; GPUI supplies the Windows manifest (PerMonitorV2 DPI awareness and common controls), avoiding duplicate MANIFEST resources.
- Keep `tm-ui::run(snapshots, commands, results)` as the boundary with `tm-app`.

## Consequences

- Private working set stays around 21-26 MB, below the 50 MB gate, with a 13 MB executable and 35 threads.
- UI and dialogs render consistently in dark theme and scale with DPI.
- The egui, Slint, and native-parity spikes were removed after the GPUI port was verified.
- Native Win32 UI code remains available in git history before this decision.
