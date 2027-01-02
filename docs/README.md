# Oxet Task Manager guide

[← Back to the start page](../README.md)

| Using Oxet | Making it yours | Good to know |
|---|---|---|
| [Processes](#processes) | [Customize mode](#customize-mode) | [Settings and files](#settings-and-files) |
| [Performance](#performance) | [Layouts](#layouts) | [What the numbers mean](#what-the-numbers-mean) |
| [Details](#details) | [Your own commands](#your-own-commands) | [Install, update, remove](#install-update-remove) |
| [Services](#services), [Startup apps](#startup-apps), [Users](#users) | [Colors](#colors), [Files and AI tools](#files-and-ai-tools) | [Known limits](#known-limits) |
| [Command center](#command-center), [Keyboard shortcuts](#keyboard-shortcuts), [Scroll bars](#scroll-bars) | [Replace Windows Task Manager](#replace-windows-task-manager) | [For developers](#for-developers) |

## Processes

![The Processes tab](images/processes-dark.png)

Processes are listed under three headings: **Apps**, **Background processes** and **Windows processes**. Click a heading to close or open it, and click an app to see the processes that belong to it.

| Column | What it shows |
|---|---|
| **Name** | The name the software gives itself |
| **Process name** | The name of the program file. Hidden at first. |
| **Status** | `Efficiency mode` when Windows saves power on it |
| **Publisher** | The company named in the program file |
| **PID** | The number Windows gives the process |
| **CPU, RAM, Disk, Network, GPU** | What it uses now. The top row shows the whole PC. |
| **GPU engine** | Which graphics card and engine it uses, such as `GPU 0 - 3D`. Hidden at first. |
| **Power** | Estimated CPU power in watts (marked `~`), apportioned from the measured CPU package energy meter when Windows provides it. Hidden at first. |
| **Power usage** | Estimated current power draw (`Very low` to `Very high`) from CPU, GPU and disk. Hidden at first. |
| **Power usage trend** | Estimated power draw over the last 2 minutes (`Very low` to `Very high`). Hidden at first. |
| **Isolation** | How Windows isolates the process (`AppContainer`, `Untrusted`, `Low`, `Restricted`, `Medium`, `High`, `System`, `Protected`, or `Partially sandboxed` for a `Medium` app group with sandboxed children). `—` when Windows denies access. Hidden at first. |
| **RAM (full)** | All its memory, including memory shared with others. Hidden at first. |
| **RAM (private/full)** | Both in one column, such as `250 MiB / 410 MiB`. Sorts by the first. Hidden at first. |
| **Command line** | The full command that started it. Can contain passwords. Hidden at first. |

Click a column header to sort. Drag its edge to change the width.

**Actions**, in the toolbar or with a right-click:

| Action | What it does |
|---|---|
| **Run new task** | Starts a program, as administrator if you want |
| **End task** | Ends the process after you confirm |
| **End process tree** | Also ends the processes it started |
| **Efficiency mode** | Tells Windows to save power on it |
| **Priority** | Gives it more or less processor time than others |
| **Pause** | Stops the updates so you can read |
| **Preview pane** | Opens a resizable side pane with live CPU, RAM, disk, network, and GPU graphs plus Priority and quick actions for the selected process |
| **Details**, **Open in Details** | Shows more about the process |
| **Select parent** | Goes to the process that started it, if that is still running |
| **Open file location** | Opens the folder of the program |
| **Copy details** | Copies everything as text |

Oxet checks that it is still the same process before it ends one, and it refuses to end itself or a process Windows needs. If Windows denies access, Oxet says so. **Settings > Integration > Run as administrator** restarts it with more rights.

### Priority

Right-click a process in Processes or Details and point at **Priority**: Realtime, High, Above normal, Normal, Below normal or Low. The check mark shows what it has now.

- On a row that stands for several processes, it changes all of them. The menu says how many.
- **Realtime** can freeze your PC, so Oxet warns you first. Windows only allows it for administrators: set up the priority helper below, or run Oxet as administrator.
- The change lasts until the process ends, unless you turn on **Permanent**.

**Permanent** keeps a priority for every start of a program:

1. Point at **Priority** and click **Permanent**.
2. Pick a priority. The first time, Windows asks for an administrator once, to set up the **priority helper**.

- It counts for every program with that file name, for everyone on the PC.
- **Settings > Permanent priorities** lists them, each with **Remove**. You can also click **Permanent** again.
- **Remove helper** there, or uninstalling Oxet, removes the helper and all of them.
- Low to High are kept by Windows itself, so nothing has to run. The helper only runs all the time while a program is set to Realtime.
- If the PC is cut off while such a program runs as Realtime, Oxet pauses permanent Realtime until you turn it on again in Settings.
- Oxet refuses programs that Windows needs, and leaves a priority alone that something else set.
- They are never part of an exported file.

See [ADR 0006](adr/0006-priority-helper.md) for how it works.

### Group by

Right-click a process and point at **Group by**, or right-click a heading:

| Group by | What you see |
|---|---|
| **Type** | Apps, Background processes and Windows processes |
| **Alphabet** | One heading per letter of the name. Layout files call this `name`. |
| **Publisher** | One heading per company, as the program file names it. That is not proof of who made it. |
| **Started by** | A tree of which process started which |
| **None** | One list, sorted by the column you chose |

- Each layout has its own choice. Closed headings stay closed after a restart.
- A search looks inside closed headings too.
- In the tree, each row shows only its own use, and **End task** ends only that process. **End process tree** also ends everything below it. Click the arrow to hide what a process started.
- A process whose parent has exited is at the left edge of the tree.

### Network use per app

Windows only lets administrators see how much each app sends and receives. Oxet uses a small service for it, so you approve it once and Oxet itself stays a normal app.

- Turn it on with **Network: activate** in the toolbar or in **Settings > Integration**. The installer can set it up too.
- The service only counts bytes per process. It starts when Oxet needs it and stops 10 seconds after.
- **Remove helper** in Settings, or uninstalling Oxet, removes it.
- While it runs, anyone signed in on the PC can read those counts.

See [ADR 0004](adr/0004-network-helper.md) for how it works.

## Performance

![The Performance tab](images/performance.png)

Every disk, active network adapter and GPU has its own page, next to CPU and RAM.

| Device | Graphs | Numbers |
|---|---|---|
| **CPU** | Total, every core | Use, speed, base speed, sockets, cores, logical processors, virtualization, processes, threads, handles, uptime |
| **RAM** | Use, what it is made of | In use, available, committed, cached, modified, standby |
| **Disk** | Active time, reading, writing | Capacity, free space, model, type |
| **Network** | Total, sending, receiving | Link speed, adapter, status |
| **GPU** | Use, dedicated and shared memory | Driver, adapter |

- **View all** shows every graph at once.
- **Show all adapters** also lists virtual and disconnected ones.
- Right-click a device, graph or number to hide it.
- One disk, adapter or GPU can have its own setup.

## Details

One flat table with every process: name, PID, status, user name, CPU, RAM, commit size, paged and non-paged pool, priority, CPU time, threads, handles, platform, architecture, start time, path and command line. A `-` means that Windows does not let Oxet read that value.

## Services

All Windows services with their PID, description, status and group. **Start**, **Stop** and **Restart** are in the toolbar. Stop and Restart ask first, and most services need Oxet to run as administrator.

## Startup apps

Apps configured to start when you sign in to Windows: per-user and all-users Registry `Run` entries, Startup folders, and installed Microsoft Store / MSIX startup tasks.

- Click a column header (**Name**, **Publisher**, **Status**, **Location**, **Command**) to sort.
- **Enable** and **Disable** write the same `StartupApproved` and `StartupTask` values as Windows Task Manager, so changes stay in sync both ways. All-users entries need Oxet to run as administrator.
- **Open file location** opens the folder of the selected startup app.

## Users

Signed-in Windows sessions with their summed CPU, RAM, Disk, Network and GPU use, and the processes running in each session.

- Click a user's arrow (or press <kbd>Enter</kbd>, <kbd>←</kbd>, <kbd>→</kbd>) to collapse or expand their processes.
- **Disconnect** locks the session without closing its apps; **Sign out** closes its apps and signs the user out. Both ask for confirmation first. Managing another user's session requires administrator access.
- Select a process under a user and press **End task** to end it.

## Command center

Press <kbd>Ctrl</kbd>+<kbd>K</kbd> and type what you want. <kbd>↑</kbd> and <kbd>↓</kbd> choose, <kbd>Enter</kbd> uses it, and <kbd>Esc</kbd> closes it.

| Type | To |
|---|---|
| A tab or a layout, such as `details` or `gaming` | Open it |
| An action, such as `pause` or `group by` | Do it |
| An action and a program, such as `end steam` | Do it with that program |
| A program, or its PID | Select it in Processes, or in Details if Processes is hidden |
| A setting, such as `theme` or `colors` | Show it in Settings |
| The name of [your own command](#your-own-commands) | Run it |

- With a program, you can use `end`, `kill`, `close` or `stop`, `end process tree`, `efficiency`, `priority`, `open in details`, `select parent`, `open file location`, `copy details`, and your own commands that use a process. The program can also come first, as in `steam end`.
- `end steam` ends everything that belongs to Steam's row in Processes. With a PID, as in `end 4120`, it ends only that process.
- Without a program, these actions are for the selected process, and its name is beside them.
- Nothing skips a question: **End task** asks here too, unless you turned that off in Settings.
- Words can be in any order, so `tree end` finds **End process tree**.
- Buttons you hid from a layout can still be used here.

## Keyboard shortcuts

You can change most of them in **Settings > Keyboard shortcuts**. These are the usual ones:

| Keys | What they do |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>1</kbd> <kbd>2</kbd> <kbd>3</kbd> <kbd>4</kbd> <kbd>5</kbd> <kbd>6</kbd> | Processes, Performance, Details, Services, Startup apps, Users |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | Settings |
| <kbd>Ctrl</kbd>+<kbd>E</kbd> | Customize mode |
| <kbd>Ctrl</kbd>+<kbd>F</kbd>, or just type | Search |
| <kbd>Ctrl</kbd>+<kbd>K</kbd> | [Command center](#command-center) |
| <kbd>↑</kbd> <kbd>↓</kbd> <kbd>Home</kbd> <kbd>End</kbd> <kbd>PgUp</kbd> <kbd>PgDn</kbd> | Select a row |
| <kbd>Enter</kbd> | Open or close a heading or group |
| <kbd>→</kbd> <kbd>←</kbd> | Open and go in, close and go out |
| <kbd>Delete</kbd> | End task, after you confirm |
| <kbd>Ctrl</kbd>+<kbd>C</kbd> | Copy the details of the selected process |
| <kbd>Esc</kbd> | Clear the search, or close what is open |

| In Performance | What they do |
|---|---|
| <kbd>↑</kbd> <kbd>↓</kbd> or <kbd>[</kbd> <kbd>]</kbd> | Next or previous device |
| <kbd>1</kbd> … <kbd>9</kbd> | Open a device |
| <kbd>V</kbd> | View all |
| <kbd>A</kbd> | Show all adapters |

### Change a shortcut

- Click the keys of an action in Settings, then press the new ones. <kbd>Esc</kbd> cancels.
- If another action has these keys, Oxet asks first. **Use here** takes them away from the other one.
- **Clear** leaves an action without a shortcut. **Reset** brings back the usual one, and **Reset all** brings back all of them.
- **Run new task**, **Pause**, **End process tree**, **Efficiency mode**, **Priority**, **Open in Details**, **Select parent** and **Open file location** have no shortcut until you give them one.
- In the right-click menu of a process, <kbd>↑</kbd> and <kbd>↓</kbd> choose, <kbd>→</kbd> opens **Priority** or **Group by**, <kbd>←</kbd> goes back, and <kbd>Enter</kbd> uses it.
- The arrows, <kbd>Enter</kbd>, <kbd>Esc</kbd> and <kbd>Tab</kbd> always work the same, and so do the keys in dialogs and Customize mode.
- A letter alone starts a search, so outside Performance a letter needs <kbd>Ctrl</kbd> or <kbd>Alt</kbd>. <kbd>Ctrl</kbd>+<kbd>Alt</kbd> together cannot be used, because it types characters on many keyboards.

Your shortcuts are for all layouts. They are also in `settings.json`, under `shortcuts`.

| In Customize mode | What they do |
|---|---|
| <kbd>Tab</kbd> | Next part |
| <kbd>←</kbd> <kbd>→</kbd> | Move the part |
| <kbd>Delete</kbd> | Remove the part |
| <kbd>Enter</kbd> on a **+** | Add a part |
| <kbd>Ctrl</kbd>+<kbd>Z</kbd> | Undo |
| <kbd>Esc</kbd> | Done |

## Customize mode

![Customize mode](images/customize-mode.png)

Press <kbd>Ctrl</kbd>+<kbd>E</kbd>, or right-click a tab, button, column, graph, device or free space and choose **Customize…**

| To | Do this |
|---|---|
| Move a part | Drag it |
| Remove a part | Press its **×** |
| Bring one back | Press **+** in the same place |
| Move the tabs | Press **Tabs: Left** at the top. They can be left, right, at the top or at the bottom. |
| Show only icons, or only text | Press **Icons and text** at the top |
| Take back a change | Press **Undo** |
| Change the right-click menu of processes | Right-click a process while you customize |

While you customize, no task can be ended and no service changed by accident. Oxet keeps **Settings**, at least one tab, and at least one of Name, Process name and PID, so you can always find your way.

You don't need Customize mode for small changes: right-click a tab, button, column, graph or device to hide it, or to add something right there.

### Hidden parts

![Hidden parts in Settings](images/hidden-parts.png)

**Settings > Hidden parts** lists everything the current layout hides, with a search and **Add back** for each part.

## Layouts

![The layout menu](images/layout-menu.png)

A layout is a complete setup: tabs, columns, toolbars, menus and the Performance page.

| Layout | Tabs | Columns |
|---|---|---|
| **Full** | Processes, Performance, Details, Services, Startup apps, Users | Name, Status, Publisher, PID, CPU, RAM, Disk, Network, GPU |
| **Simple** | Processes, Performance | Name, CPU, RAM |
| **Gaming** | Processes, Performance | Name, CPU, GPU, RAM |

- **New layout from this one** makes a copy you can change.
- Drag layouts in **Settings > Layouts** to change their order, and choose where the switcher is.
- **Reset layout** brings back how the layout was at first. **Restore built-in layouts** brings back ones you deleted.
- Oxet only collects what the open layout shows, so a small layout is lighter.

### Export and import

**Settings > Layouts > Export and import** saves what you like to a file, for a friend or for your other PC. Both buttons are in the [Command center](#command-center) too: type `export` or `import`.

**Export…** and **Import…** show the same list, and you tick what you want. The one who gets the file chooses again, so nobody has to take everything.

| You can tick | Good to know |
|---|---|
| Each layout | An imported one is always new and replaces nothing. If it is the only one, it opens. |
| Each color of the dark and the light theme | Only colors you changed are in the list. |
| Each keyboard shortcut | Only ones you changed. If another action has the same keys, it loses them, and the list says so first. |
| Each of your commands | On the other PC, it waits for an OK and cannot run before. The path of its program can contain your Windows user name. |
| Theme, scroll bars, switcher position, refresh interval, confirmation, last page | The list shows what you have now next to what the file brings. |

- An export starts with only the open layout ticked. An import starts with everything ticked that this PC can use.
- **Undo** takes back the whole import. Later, use **Undo last import** in the same place in Settings, until you change one of those things yourself or close Oxet.
- **What you set for a single disk, network adapter or GPU stays out** unless you tick it, because that names the hardware of your PC.
- If a file has a mistake, Oxet says what is wrong and in which line, and changes nothing.
- Network use per app, running as administrator, replacing Windows Task Manager and loading changes from outside are never in a file. Everyone turns those on themselves.
- On the keyboard: arrows to move, <kbd>Space</kbd> to tick, <kbd>←</kbd> and <kbd>→</kbd> to close and open a section, <kbd>Ctrl</kbd>+<kbd>A</kbd> for everything, <kbd>Enter</kbd> to go on.

## Colors

**Settings > Colors** changes Oxet's own colors: 16 of them, from the window and its texts to the graph of each device. Click one, then drag in the picker or type a code such as `#e05a2b`. All of Oxet shows it while you choose.

| To | Do this |
|---|---|
| Keep the color | **Done**, <kbd>Enter</kbd>, or click somewhere else |
| Go back to the one before | **Cancel** or <kbd>Esc</kbd> |
| Bring back the usual color | **Reset** next to it |
| Bring back every usual color of the theme | **Reset all** |

- The dark and the light theme have their own colors. The list shows those of the theme you see.
- **Other parts follow.** Tabs, tables, menus and lines follow the window, and buttons and high usage follow the accent, until you give them a color of their own. If you choose a bright window in the dark theme, the texts turn dark.
- **Oxet warns you** when a text or graph gets hard to read, and still lets you use the color. The list of colors always keeps its usual ones, so you can find the way back.
- Colors are for all layouts, and stay after a restart. They are also in `settings.json`, under `colors`.
- The logo is not in the list. It follows the accent color of Windows.

## Your own commands

<img src="images/own-command.png" width="620" alt="The New command dialog">

Add a program to the right-click menus and toolbars of Processes and Details: press **+ > New command…** while customizing, or use **Settings > Your commands**.

Options can use these parts of the selected process:

| Text | Becomes | Example |
|---|---|---|
| `{pid}` | Its number | `1234` |
| `{name}` | The name of its program file | `notepad.exe` |
| `{path}` | The full path of the program | `C:\Windows\System32\notepad.exe` |
| `{folder}` | The folder of the program | `C:\Windows\System32` |

Put quotes around the ones that can contain spaces, such as `"{path}"`. The example in the picture scans the selected program with Windows Defender:

| Field | Value |
|---|---|
| Program | `C:\Program Files\Windows Defender\MpCmdRun.exe` |
| Options | `-Scan -ScanType 3 -File "{path}"` |

**Safety**

- The preview shows exactly what will run.
- Commands run with normal rights, even when Oxet runs as administrator. Windows allows them at most 1,023 characters then.
- On PCs where everything runs as administrator, there are no normal rights. Oxet shows the full command and asks every time there.
- One marked **Run as administrator** always shows the full command and asks.
- Batch files and shells such as PowerShell can only use `{pid}`, because a program could pick a name that a shell would run.

## Files and AI tools

![A layout file is changed outside Oxet, and Undo brings it back](images/ai-tool.gif)

Oxet keeps everything it shows in JSON files. You can change them in a text editor, or let an AI tool do it.

1. Turn on **Settings > Files and AI tools > Load changes made outside Oxet**. While it is off, Oxet only reads its files when it starts.
2. Press **Open the folder**, and change a file. Oxet shows it within a second.

### Layouts

Each file in `layouts` is one layout, and a new file is a new layout. Use small letters, numbers and `-` in its name. You can leave out what should stay as it is:

```json
{
  "version": 1,
  "name": "Gaming small",
  "content": {
    "tabs": ["processes", "performance"],
    "columns": ["name", "cpu", "gpu", "ram"],
    "pages": { "tab_side": "bottom" }
  }
}
```

To send a layout to someone, use [Export](#export-and-import) instead of its file here, which can name the devices of your PC.

| What happens | What Oxet does |
|---|---|
| A file is changed | Shows it, with **Undo** |
| A file has a mistake | Keeps the layout as it was, and says what is wrong and in which line |
| You are customizing, or have a menu or dialog open | Waits until you are done |
| You changed the same layout in Oxet meanwhile | Keeps yours |
| A layout file is deleted | Writes it again. You delete layouts in Oxet. |
| Oxet is closed | Shows the change at the next start |

**Restore layouts** brings back how things were before a round of changes.

`settings.json` has the theme, your colors, the open layout and your changed shortcuts: `{ "theme": "light", "colors": { "light": { "accent": "#c2410c" } }, "open_layout": "gaming", "shortcuts": { "pause": "f5" } }`.

### Commands from outside

`commands.json` has [your own commands](#your-own-commands). One that was added or changed outside Oxet is under **Waiting for your OK** in Settings, and in no menu, until you have seen it in full and approved it. While one waits, notices about changes from outside have **Look at it** too.

### Let an AI tool do it

Oxet comes with no AI. If you use a tool that can edit files and reads skills, press **Add** next to it in **Settings > Files and AI tools**, and start the tool again.

| Folder | For |
|---|---|
| `.agents\skills\oxet` in your user folder | OpenCode, DeepSeek Harness, and other tools that share this folder |
| `.claude\skills\oxet` in your user folder | Claude Code |

Then ask it, for example: *"Make an Oxet layout for gaming with only CPU, GPU and RAM."*

The skill is a text that explains the files and says where they are on this PC, and a list of every part Oxet can show. Oxet writes both, renews them after an update, and removes them again with **Remove**. It never changes a skill that is not its own.

**Good to know**

- Oxet writes nothing into these files about what is running. What else an AI tool may do on your PC depends on the tool and what you allow it, not on Oxet.
- A tool sees your disks as "Disk 0" in `this-pc.json`. If a layout has something of its own for one device, its file contains the model of that device.

See [ADR 0005](adr/0005-files-and-ai-tools.md) for how it works.

## Replace Windows Task Manager

**Settings > Integration > Replace Windows Task Manager** makes <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Esc</kbd> open Oxet. Windows asks for an administrator once. It is off at first, and turning it off brings Windows Task Manager back.

Oxet uses the `Debugger` value that Windows has for this (`Image File Execution Options\taskmgr.exe`). If another app already set it, Oxet leaves it alone. The screen behind <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Del</kbd> cannot be replaced.

## Scroll bars

Wherever there is more than fits, a scroll bar shows how much there is and where you are. Drag it, or click above or below its handle to move one page.

Choose in **Settings > Appearance > Scroll bars**:

| Choice | How it looks |
|---|---|
| **Automatic** | Thin, and wider when you point at it |
| **Always wide** | Always easy to grab |
| **Hidden** | No scroll bars. The mouse wheel, touchpad and keyboard still scroll. |

## Settings and files

Everything is in `%LOCALAPPDATA%\Oxet\Task Manager`:

| File | What is in it |
|---|---|
| `layouts\` | One file for each layout |
| `settings.json` | The theme, your colors, the open layout and your changed shortcuts |
| `commands.json` | Your own commands |
| `ui-state.json` | Everything else, such as the window position |
| `before-change\` | The copy from before something was changed outside Oxet |
| `last-change.json`, `last-saved.json`, `this-pc.json` | Written by Oxet while it loads changes from outside |
| `updates\` | A new version that was downloaded and waits for you |

Oxet has no telemetry and no account. It only uses the internet to [look for updates](#updates), and you can turn that off.

## Install, update, remove

| Download | What it does |
|---|---|
| `OxetTaskManager-Setup-<version>-x64.exe` | Installs for everyone on the PC, in `Program Files`. Adds a Start menu shortcut, a desktop shortcut if you want, and can set up the network helper. Windows asks for an administrator once. |
| `OxetTaskManager-<version>-x64-portable.zip` | Extract it and run `oxet-task-manager.exe`. Keep the two programs in the same folder. |
| `SHA256SUMS.txt` | Checksums of both files |
| `update.json`, `update.json.sig` | For Oxet itself, to check an update. You do not need them. |

To check a download, compare this with the line in `SHA256SUMS.txt`:

```powershell
Get-FileHash .\OxetTaskManager-Setup-*-x64.exe
```

- **Update:** press **Update** when Oxet tells you about a new version, or run the new installer. Settings and layouts stay. Versions up to 0.3.10 cannot update themselves.
- **Remove:** uninstall it in Windows Settings. This also removes both helpers and the permanent priorities, brings back Windows Task Manager, and removes the shortcuts Oxet made for you. Your settings stay. Delete the folder above to remove them too.

### Updates

While it is open, Oxet asks GitHub once a day for a new version. When there is one, a message in the corner offers **Update**, **Later**, **Skip this version** and **What's new**.

Choose in **Settings > Updates**:

| Choice | What Oxet does |
|---|---|
| **Automatic** | Downloads and checks the new version, then asks you. This is the default. |
| **Tell me** | Only tells you. It downloads when you press **Update**. |
| **Off** | Never contacts GitHub by itself. **Check now** still works. |

- **Update channel:** choose **Stable** (only finished releases) or **Beta** (also offers test versions such as `0.3.11-beta.1` before they reach Stable, and moves onto Stable when the finished release comes out). Switching back to **Stable** while on a beta waits for the next finished release.
- After you press **Update**, Windows asks for an administrator. Oxet then closes, and opens again as the new version. If you say no, nothing changes.
- **Later** hides the message until you open Oxet again. **Skip this version** hides it until there is a newer one.
- The portable version shows the message with a link and downloads nothing.
- Oxet refuses an installer that does not have its signature, or that was changed.
- GitHub sees your IP address, as with any website, and that the request comes from Oxet. Nothing about you or your PC is sent.

See [ADR 0007](adr/0007-updates.md) for how it works.

## What the numbers mean

These are our own definitions. They are close to Windows Task Manager, but not always the same.

| Number | For a process | In the top row |
|---|---|---|
| **CPU** | Its share of the time of all logical processors | How busy the whole CPU is |
| **RAM** | Private working set, like the Memory column in Windows Task Manager | Share of all RAM in use |
| **Disk** | Bytes read and written per second | Share of time the disks are busy, at most 100% |
| **Network** | Bytes sent and received, without traffic inside the PC, as Mbps | How busy the busiest adapter is |
| **GPU** | All GPU engines it uses together, at most 100% | The busiest engine |
| **Power** | Estimate (`~`): measured CPU package watts multiplied by its CPU share (`—` if Windows has no energy meter). Idle package power is not assigned to processes. | Measured CPU package power in watts (`\Energy Meter`) |
| **Power usage** | Estimate (`Very low` to `Very high`) from its current CPU, GPU and disk activity | `Est.` (no hardware per-process sensor) |
| **Power usage trend** | Estimate (`Very low` to `Very high`) smoothed over the last 2 minutes | `Est.` (no hardware per-process sensor) |

- `—` means that Windows gave no value.
- CPU, RAM, disk, threads and handles are also right for protected processes and those of other users. Only their command line, user name, priority and architecture can be missing.
- Graphs show the last 60 updates. That is one minute with an update every second, and you can choose 1, 2 or 5 seconds.

## Known limits

- The downloads are not signed for Windows yet.
- You can select one process at a time.
- There is no App history page yet.
- Oxet has not been fully tested with Narrator, and the switches in Settings need a mouse.
- Groups can differ from Windows Task Manager.

The [roadmap](https://github.com/Oxet-Team/oxet-task-manager/issues/34) shows what comes next.

## For developers

### Rules we keep

- **Native only.** No web view, browser engine or language runtime.
- **Light.** At most 50 MB of private working set, no constant redrawing, and nothing left running after you close it. The helpers stop within 10 seconds. Only a permanent Realtime keeps the priority helper running.
- **One app, one repository.**

### Build and check

You need Windows 10 or 11 (x64), Rust (`rustup` picks the version from `rust-toolchain.toml`) and the Visual Studio Build Tools with **Desktop development with C++**.

```powershell
cargo run --bin oxet-task-manager             # open the app
cargo run --bin oxet-task-manager -- --dump   # print one reading and exit

cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

A developer build runs next to an installed Oxet. Both use the same settings folder.

To build the installer and the portable zip into `dist/`, with Inno Setup 6 installed:

```powershell
pwsh ./scripts/package.ps1
```

Pushing a `v*` tag that matches the version in `Cargo.toml` publishes a release (`v0.3.11` as Stable, `v0.3.11-beta.1` as a Beta pre-release). It is signed for updates with the secret `OXET_UPDATE_KEY`, which `scripts/new-update-key.ps1` makes once. Running the Release workflow by hand from a branch builds artifacts without publishing, or can sign and publish a version directly when **publish** is ticked.

### How it is built up

| Folder | What is in it |
|---|---|
| `crates/tm-core` | The rules, without Windows or UI: layouts, rates, sorting, commands |
| `crates/tm-win` | Reading from Windows, and actions such as End task |
| `crates/tm-net` | Network use per process, and its helper service |
| `crates/tm-priority` | Permanent priorities, and their helper service |
| `crates/tm-service` | What both helper services share |
| `crates/tm-update` | Finding, checking and starting updates |
| `crates/tm-ui` | The window, made with GPUI |
| `crates/tm-app` | The program that puts it together |
| `installer`, `scripts` | Installer and packaging |

```mermaid
flowchart LR
    W[Windows] --> C[tm-win<br>collects] --> R[tm-core<br>works out rates] --> U[tm-ui<br>shows]
    N[tm-net<br>helper service] --> C
    P[tm-priority<br>helper service] --> C
    U -- needs only what is shown --> C
    U -- End task and other actions --> A[tm-win<br>actions] --> W
    F[JSON files] -- changed by you or an AI tool --> U
```

- The window never waits for Windows. Reading and actions have their own threads.
- A process is known by its PID and start time, so a reused PID never gets the history of another process.

### Where the numbers come from

| Data | Source |
|---|---|
| CPU, memory, disk, threads, handles | One list for all processes (`NtQuerySystemInformation`) |
| Private working set, disk activity, adapters, GPU, CPU energy meter | Windows performance counters (PDH) |
| Network per process | Windows event tracing (ETW), through the helper |
| Efficiency mode | `ProcessPowerThrottling` |
| Isolation | `GetProcessInformation` (`ProcessProtectionLevelInfo`) and process token (`TokenIsAppContainer`, `TokenIntegrityLevel`, `IsTokenRestricted`) |
| Priority | `GetPriorityClass` and `SetPriorityClass` |
| Name and publisher | Version information of the program file |

### Decisions and measurements

| Decision | Measurement |
|---|---|
| [0001: Native UI and collector](adr/0001-native-ui-and-collector.md) | [First baseline](measurements/m0-baseline.md) |
| [0002: Native Win32 UI](adr/0002-native-win32-ui.md) | [Choosing the UI library](measurements/stack-decision.md) |
| [0003: GPUI](adr/0003-gpui-ui.md) | [Customize mode](measurements/customize-mode.md) |
| [0004: Network helper](adr/0004-network-helper.md) | [Network helper](measurements/network-helper.md) |
| [0005: Files and AI tools](adr/0005-files-and-ai-tools.md) | [Customize everything](measurements/customize-everything.md) |
| [0006: Priority helper](adr/0006-priority-helper.md) | About 2 MB of RAM and 0.2% of one core, only while a program has a permanent Realtime |
| [0007: Updates](adr/0007-updates.md) | – |
| Per-process history (`#20`) | [Process history](measurements/process-history.md) |

Please read [CONTRIBUTING](../CONTRIBUTING.md) before you open a pull request.
