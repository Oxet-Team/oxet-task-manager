# Per-process history memory measurement (#20)

Per-process history (`tm_core::ProcessHistory`) keeps recent RAM, CPU, disk, network, and GPU samples per live process for the Processes preview pane (`#21`) and process export (`#22`).

## Design

- **Zero cost when idle:** Nothing is recorded when no active feature needs per-process history. Calling `ProcessHistory::clear()` frees the map and backing buffers (`0 B`).
- **Fixed-size 24-byte sample (`ProcessSample`):**
  - `seq: u32` (4 B) — monotonic sample counter for aligning multi-process groups
  - `cpu_percent: f32` (4 B)
  - `ram_kib: u32` (4 B) — private working set in KiB (`u32::MAX` = unavailable, covers up to ~4 TiB)
  - `disk_bytes_per_sec: f32` (4 B)
  - `network_mbps: f32` (4 B, `NaN` = unavailable)
  - `gpu_percent: f32` (4 B, `NaN` = unavailable)
  - Verified at compile time via `assert!(std::mem::size_of::<ProcessSample>() == 24)`.
- **Lazy growth & exited-process pruning:** Each live process gets a `VecDeque<ProcessSample>` that grows only as samples arrive up to `capacity = (minutes * 60_000) / refresh_ms` (capped at `600` samples). Processes that exit are pruned on the very next sample.
- **Hard memory ceiling:** `MAX_HISTORY_BYTES = 8 MiB` trims oldest samples if an extreme process count would otherwise exceed the cap, keeping total footprint well inside Oxet's 50 MB private working set target.

## Measured memory cost (1s refresh interval)

| Window | Max samples / process | 300 processes (raw data) | 300 processes (with `VecDeque` + `HashMap` slack) | 500 processes (raw data) |
|---|---|---|---|---|
| 1 min | 60 | 0.41 MiB | ~0.46 MiB | 0.69 MiB |
| 2 min | 120 | 0.82 MiB | ~0.91 MiB | 1.37 MiB |
| 5 min (default) | 300 | 2.06 MiB | ~3.55 MiB | 3.43 MiB |
| 10 min | 600 | 4.12 MiB | ~7.08 MiB | 6.87 MiB |

At 2s or 5s refresh intervals, sample counts and memory scale down by 2× and 5× respectively.

## Verification

Covered by unit tests in `crates/tm-core/src/history.rs`:
- `sample_size_and_idle_memory_are_minimal` (confirms 24-byte layout and `0 B` idle footprint)
- `ring_respects_minutes_refresh_and_prunes_exited_processes`
- `combined_series_sums_group_members_aligned_by_sequence`
- `measured_memory_stays_within_budget_at_scale` (300 processes × 300 samples < 5 MiB; hard budget enforcement verified at 256 KiB cap)
