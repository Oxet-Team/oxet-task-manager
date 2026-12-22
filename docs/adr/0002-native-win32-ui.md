# ADR 0002: Native Win32 UI for Oxet Task Manager

- **Status:** Superseded by ADR 0003 (GPUI UI)
- **Date:** 2026-12-21
- **Supersedes:** ADR 0001's WGPUI UI decision (collector/domain decisions remain)

## Context

The WGPUI/WGPU implementation delivered the table, grouping, search, and actions, but release measurements on the development desktop showed a fixed resource floor incompatible with Oxet's low-resource goal:

| Counter | WGPUI release | Win32 release |
|---|---|---|
| Working set, idle | 205–217 MB | **24.3 MB** |
| Private working set | 156 MB | **7.3 MB** |
| Private commit | 388 MB | **8.3 MB** |
| Threads | 90 | **9** |
| Handles | 797 | **294** |
| Executable | 16.15 MB | **1.66 MB** |
| GPU dedicated / shared | 187.8 MB / 99.2 MB | not measured; native GDI/ComCtl32 controls |

WGPUI 0.4.1 hardcodes `PowerPreference::HighPerformance`, `Backends::all()`, default WGPU device limits, and several unconditional 16 MB GPU buffers (quads, monosprites, shadows, underlines, poly sprites, path vertices ≈ 97 MiB before pipelines/textures). Most threads and memory were therefore framework/runtime overhead, not process data.

## Decision

- Replace `tm-ui` with **native Win32 common controls** and a classic message loop.
- Use a virtual owner-data ListView (`LVS_OWNERDATA`) with `LVN_GETDISPINFO` for the process table so only visible cells are materialized by the control.
- Use native Edit, Button, Static, popup menus, message boxes, and the Windows Run dialog for interaction.
- Keep `tm-core` and `tm-win` unchanged; actions stay in the separate worker thread.
- Remove WGPUI/WGPU from the dependency graph.

## Consequences

- Memory drops by roughly an order of magnitude and meets the initial ≤50 MB target on this desktop.
- UI styling is native Windows rather than custom-rendered; dark mode, icons, and richer visuals are deferred.
- Native controls bring standard UI Automation providers, though a dedicated accessibility validation pass is still required.
- The table is no longer constrained by WGPU; future visual richness should be added with native drawing or Direct2D only where measured value justifies it.
