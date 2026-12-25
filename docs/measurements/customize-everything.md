# Customize everything: resource use

Measured 2026-12-26 with the released v0.2.0 and a release build of commit `521869e`, on Windows 11 with an AMD Ryzen 5 3400G (8 logical processors) and 15.8 GB of RAM.

**Method:** the same as in [customize-mode.md](customize-mode.md). 1s refresh, not elevated, default window size, a separate settings folder for each run, 60 seconds to settle and 60 seconds of samples, three rounds in the order shown. CPU is a percentage of one core; RAM is the private working set. Other apps were open during the runs. Network use per app was off.

| Layout | CPU, three runs | CPU median | RAM, three runs (MB) | RAM median |
|---|---|---:|---|---:|
| v0.2.0 (Full) | 8.84, 7.35, 7.57 | 7.57% | 28.1, 35.7, 27.7 | 28.1 MB |
| Full | 7.77, 7.07, 7.62 | 7.62% | 28.0, 36.2, 27.8 | 28.0 MB |
| Simple | 4.13, 3.76, 3.92 | 3.92% | 24.5, 24.2, 24.6 | 24.5 MB |
| Gaming | 3.72, 3.92, 3.64 | 3.72% | 24.4, 24.4, 24.3 | 24.4 MB |

## Result

- **Full is no heavier than v0.2.0.** The medians differ by 0.05 points of CPU and 0.1 MB of RAM, far less than one run differs from the next.
- **Every run stayed under 50 MB.** The highest was 36.2 MB.
- In the second round both versions used about 8 MB more, with about 15 more threads. It happened to v0.2.0 as well, so it does not come from this change.
- The network helper is measured separately in [network-helper.md](network-helper.md): 2.4 MB while it is on.

## Not measured

- The small fixes made after `521869e`. None of them adds work while the app is idle.
- Running as administrator, other hardware, and refresh intervals other than 1s.

## Later: one process list for everything

CPU, RAM, disk, threads and handles now come from one list that Windows keeps, instead of a request per process. Median of three rounds, 30 seconds after the start, 40 seconds each, on the same PC:

| Layout | CPU of one core before | after | Private RAM before | after |
|---|---|---|---|---|
| Full | 8.42% | 3.84% | 27.7 MB | 28.0 MB |
| Gaming | 3.92% | 3.65% | 24.4 MB | 24.8 MB |
