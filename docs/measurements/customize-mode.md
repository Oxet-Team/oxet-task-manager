# Customize mode: resource use

Measured 2026-12-25 with release builds of v0.1.1 and commit `253aedd`, on Windows 11 with an AMD Ryzen 5 3400G (8 logical processors) and 15.8 GB of RAM.

**Method:** 1s refresh, not elevated, default window size, a separate settings folder for each run. Each run settled for 60 seconds and was then sampled for 60 seconds. Three rounds, in the order shown. CPU is a percentage of one core; RAM is the private working set. Other apps were open during the runs.

| Layout | CPU, three runs | CPU median | RAM, three runs (MB) | RAM median |
|---|---|---:|---|---:|
| v0.1.1 | 8.73, 7.31, 8.03 | 8.03% | 26.4, 26.6, 26.3 | 26.4 MB |
| Full | 8.05, 7.60, 8.26 | 8.05% | 27.3, 27.8, 26.8 | 27.3 MB |
| Simple | 4.05, 4.01, 4.17 | 4.05% | 23.8, 23.7, 23.7 | 23.7 MB |
| Gaming | 4.05, 3.89, 10.24 | 4.05% | 24.2, 24.2, 25.2 | 24.2 MB |
| Simple, Processes tab only | 3.54, 4.40, 5.78 | 4.40% | 23.8, 23.7, 23.3 | 23.7 MB |

## Against the targets

| Target | Result |
|---|---|
| Every layout under 50 MB | **Met.** The highest run was 27.8 MB. |
| Full uses no more CPU than v0.1.1's highest run | **Met.** 8.05% against 8.73%. |
| Full uses no more RAM than v0.1.1's highest run | **Missed.** 27.3 MB against 26.6 MB, about 0.9 MB more than v0.1.1's median. |
| Simple with only the Processes tab uses less CPU than Full | **Met.** 4.40% against 8.05%. |

The third Gaming run (10.24%) and the spread in the last row suggest other activity on the PC late in the third round.

## Where the saving comes from

Time saved per refresh by skipping one kind of data. Medians of nine alternating comparisons with collecting everything, which took about 100 ms.

| Skipped | Median saving | Range |
|---|---:|---|
| Details fields (threads, handles, priority, user, architecture) | 42.8 ms | 34.8 to 67.3 |
| GPU | 4.9 ms | -17.1 to 18.2 |
| Private RAM | 4.8 ms | -7.0 to 34.4 |
| Services | 2.3 ms | -19.2 to 13.4 |
| Command line | -0.2 ms | -18.9 to 23.4 |

Only the Details saving is clearly larger than the noise on this PC. Command lines are still skipped when not shown because they can contain passwords, not to save time.

## Not measured

- Running as administrator, where per-process network tracking is active.
- Other hardware, and refresh intervals other than 1s.
