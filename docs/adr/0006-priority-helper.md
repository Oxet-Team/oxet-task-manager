# ADR 0006: A small service for permanent priorities and Realtime

**Status:** Accepted

## Problem

A priority set in Oxet lasts until the program closes. Keeping it for the next start means writing to a place only administrators can write to, and Realtime needs administrator rights each time. People should approve this once, not for every change.

## Decision

A separate program, `oxet-priority-helper.exe`, runs as a Windows service named `OxetPriorityHelper`. It is off until someone turns it on, and Windows asks for an administrator only then. Without it, priorities work as before.

- **Low to High, permanent:** the helper writes `CpuPriorityClass` under `Image File Execution Options\<name>\PerfOptions`. Windows applies it at each start, so the helper does not have to run.
- **Realtime, permanent:** Windows ignores Realtime in that setting. The helper starts with Windows and sets Realtime itself when the program starts. It only does this while there is such a choice.
- **Realtime until the program closes:** Oxet asks the helper, and stays a normal app.
- **Otherwise it is not running.** It starts on demand and stops 10 seconds after the last connection closes.
- **Its own list.** The helper remembers which choices Oxet made. Settings shows them, each with a way to remove it. Removing the helper removes these choices and nothing else.

A choice counts for every program with that file name.

## Two helpers, not one

The network helper only reads and accepts no input. This one changes things. Together, each would have the rights of both, and turning one on would turn on the other.

## Safety

Other programs on the PC can try to talk to the helper, so it treats every request as hostile:

- Only the account that turned it on can connect. Other accounts need their own approval.
- There are four requests: set, remove, Realtime for one process, and go on after a pause. The priority is one of six values. A name must be a plain `.exe` file name without a folder.
- It refuses programs Windows needs, by name. For Realtime it also checks the critical mark of the process.
- Realtime for one process works only for processes of the account that asks, and only if the start time still matches. A permanent Realtime works only for accounts that turned the helper on.
- Any program of such an account can ask for a priority, also a low one for a program of someone else. That is what approving the helper allows.
- It writes one registry value, `CpuPriorityClass`, and never any other. Other values in that place can start a different program.
- If something else already set that value, it is left alone and Oxet says so.
- It keeps only the privileges it needs, and its file is always in Program Files.

## If Realtime freezes the PC

- The warning stays, and says more when the choice is permanent.
- The helper notes when it sets a permanent Realtime and clears the note when Windows shuts down properly. If the note is still there at the next start, the PC was cut off, so the helper pauses all permanent Realtime choices. Settings says so and can turn them on again.
- The helper does not run in Safe Mode.

## Rejected

- **Asking for an administrator at each change:** what this replaces.
- **A scheduled task that runs Oxet as administrator:** see ADR 0004.
- **Keeping the helper running for all choices:** uses memory for something Windows does by itself.

- **Listing all programs with their names each second:** 1.1% of one core. Asking for the process IDs and looking up only new names costs 0.2%.

## Checked on a real PC

Windows 11 24H2, 275 processes, release build, with `ping.exe`:

| What | Result |
| --- | --- |
| High, Low and Below normal at the next start | Set by Windows, helper not running |
| Permanent Realtime at the next start | Set within a second |
| `CpuPriorityClass` 4 (Realtime) without the helper | Ignored: the program starts as Normal |
| Memory while it waits | 1.5 MB private working set, 2.0 MB private bytes |
| CPU while it waits | 0.16% of one core |
| Helper ended by force during Realtime | Paused at the next start, and on again from Settings |
| A priority something else set | Left alone, and Oxet says so |
| Helper replaced with `--after-update` | Choices kept |
| Helper removed | Service, folder, choices and registry keys gone |

Not tried: restarting the PC, a real power cut, and a second account.
