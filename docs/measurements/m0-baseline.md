# M0 resource baseline

- **Date:** 2026-12-20
- **Build:** `cargo build --release --bin oxet-task-manager` (thin LTO, `codegen-units = 1`, symbols stripped)
- **Executable size:** 16.15 MB
- **Machine:** Windows 11 IoT Enterprise LTSC, build 26100, AMD Ryzen 5 3400G (4 cores / 8 logical processors, Radeon Vega integrated graphics), 16 GB RAM

## Method

1. Started `target/release/oxet-task-manager.exe` from PowerShell.
2. Waited 6 seconds, then read `WorkingSet64`, `PrivateMemorySize64`, and `TotalProcessorTime`.
3. Waited another 10 seconds and read them again.
4. Idle CPU is `delta(TotalProcessorTime) / 10 s`, shown both as a percentage of one core and normalized across 8 logical processors.
5. Visually checked the window (191 processes listed, live sample counter advancing at 1 Hz).

This is a quick single-run baseline, not a statistically rigorous benchmark. The machine is a mainstream desktop, not the low-end reference machine or VM/RDP session required by the plan.

## Results

| Metric | Initial target | M0 release | Status |
|---|---|---|---|
| Executable size | Track from baseline | 16.15 MB | Recorded |
| Working set, idle visible | ≤50 MB target | **221.7 MB** | Missed (~4.4× target) |
| Private bytes, idle visible | Part of the memory target | **377.5 MB** | Missed |
| Idle CPU, normalized to 8 logical CPUs | <0.5% | **0.27%** | Passes normalized target |
| Idle CPU, percentage of one core | — | **2.19%** | Higher than desired |
| Window behavior | Opens, updates | Opens, sampling at 1 Hz, responds | Passes |
| GPU use between updates | No continuous redraw | Not measured with a GPU counter yet | Unverified |

For reference, the `dev` build measured 386 MB working set / 544 MB private bytes, but debug numbers are not representative of release behavior.

## Interpretation

The first release baseline **fails the memory target by a wide margin**. The idle CPU target passes only when normalized across the system; the app is consuming roughly 2.2% of one logical processor while sitting open at 1 Hz.

Hypotheses to test before assuming all memory is framework overhead:

- WGPU/D3D12 device, swapchain, and graphics driver allocations dominate private bytes.
- WGPUI startup assets and font/text services contribute to working set.
- The M0 sampler opens processes individually once per second, which may explain most of the per-core CPU cost.
- The visible window and Radeon Vega driver may reserve memory differently from the eventual reference laptop.

## Required follow-up before M1 expands

1. Measure an empty WGPUI window and a no-sampler variant to attribute the memory.
2. Inspect WGPU backend/feature choices (Windows backend, surface configuration, unnecessary features or embedded HTTP/asset stacks).
3. Replace per-process handle sampling with a bulk `NtQuerySystemInformation` provider and measure CPU again.
4. Measure GPU counters and repeat on a low-end laptop and a VM/RDP session.
5. If a simple WGPUI window cannot get near the memory budget after investigation, escalate the UI-framework decision per ADR 0001 instead of building more screens on top of it.

**Decision status:** M0 foundation is complete, but the WGPUI review gate is **not passed**. Do not treat 200–380 MB as acceptable for an Oxet system utility.

## Update 2026-12-21: full metric table and collectors

After removing the banner/cards/footer and adding Publisher, Efficiency mode, disk, GPU, network-headers, and PDH/ETW collectors, the release build (same machine and 10-second method) measured:

| Metric | M0 dashboard | Full metric table |
|---|---|---|
| Working set, idle | 221.7 MB | **205.3 MB** |
| Private bytes, idle | 377.5 MB | **381.1 MB** |
| Idle CPU, one core | 2.19% | **2.81%** |
| Idle CPU, normalized to 8 logical CPUs | 0.27% | **0.35%** |

The table UI itself did not reduce memory materially. The additional collector work raised per-core CPU from about 2.2% to 2.8%, so a bulk `NtQuerySystemInformation` sampler and memory attribution are the next priorities. Per-process network via ETW was inactive in this non-elevated run; elevated measurements are still needed.

## Update 2026-12-21: native Win32 UI (WGPUI removed)

After ADR 0002 replaced the WGPU UI with native Win32 common controls (virtual owner-data ListView), the release exe measured on the same machine after 8 seconds idle:

| Metric | WGPUI full table | Win32 native UI |
|---|---|---|
| Executable size | 16.15 MB | **1.66 MB** |
| Working set | 205.3–216.9 MB | **24.3 MB** |
| Working set – Private (Task Manager's Memory column) | 156.3 MB | **7.3 MB** |
| Private commit | 381.1–387.7 MB | **8.3 MB** |
| Threads | 90 | **9** |
| Handles | 797 | **294** |

Notes:
- Win32 private working set is read via `\Process(oxet-task-manager)\Working Set - Private`.
- The WGPUI process was measured with GPU dedicated 187.8 MB + shared 99.2 MB; the native UI uses GDI/ComCtl32 and was not GPU-counter profiled.
- Idle CPU for the native build, low-end/VM/RDP behavior, and UI Automation/Narrator checks still need to be measured.
- The table's Memory column still displays full working set; switching it to private working set is a pending metric fix.

## Update 2026-12-21: dark Task Manager-style theme

After adding the dark DWM title bar, custom-drawn two-line header, owner-drawn virtual ListView rows, owner-drawn rounded buttons, and custom search border, the release build measured:

| Metric | Native light | Native dark |
|---|---|---|
| Working set | 24.3 MB | **22.1 MB** |
| Working set – Private | 7.3 MB | **7.3 MB** |
| Private commit | 8.3 MB | **8.3 MB** |
| Threads | 9 | **9** |
| Handles | 294 | **269** |
| Executable | 1.66 MB | **1.67 MB** |

The dark visual layer added no measurable memory cost.
