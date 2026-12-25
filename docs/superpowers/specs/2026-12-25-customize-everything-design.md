# Customize everything: design

- **Status:** Approved 2026-12-25
- **Issue:** #3 (the rest of Customize mode). It can be closed once this ships.
- **Builds on:** [Customize mode and layouts](2026-12-25-customize-mode-design.md). Its rules still apply unless this document changes them.

## Why

Oxet should feel like it belongs to the person using it. Today people can change Processes and choose which tabs they see, but the sidebar is fixed on the left and the other three pages cannot be changed. This finishes the job.

## Goals

- Put the tabs on any side of the window.
- Hide, move and add back everything on Performance, Details and Services.
- Let one device look different from the others, without making people set up every device.
- Let people add their own commands to the right-click menus and toolbars.
- Let any AI tool someone already uses customize Oxet for them, if they turn that on.
- Make everything that can be removed easy to bring back.
- Fix the ten known bugs, starting with the two that could close the wrong program.

## Not part of this project

- Changing keyboard shortcuts (#13) and the Ctrl+K command center (#14). Oxet has fixed shortcuts today, and hiding a button does not turn its shortcut off.
- Any AI model inside Oxet, and semantic search (#32), which is a separate project.
- Colors (#15), and import and export (#16).
- Grouping processes differently (#10), a right-click menu in Services (#23), sorting in Services, and new columns or measurements.
- Free-form panels that can be placed anywhere.

## This would be a failure if

- Someone cannot find their way back to Settings.
- A layout someone already has looks different after the update.
- Someone ends the wrong process or stops the wrong service because of what they hid.
- Someone hides something and cannot get it back.
- An AI tool, or a file from someone else, can make Oxet run something the person did not approve.
- Private working set goes above 50 MB.

## What the user decided

- As customizable as possible: people choose what they see, what they do not see, and the order.
- The sidebar can move to the right, or become tabs along the top or bottom.
- The device list on Performance can do the same.
- Nobody should feel locked in.
- Any AI tool ("harness") the person uses, such as OpenCode, Claude Code or DeepSeek Harness, may customize Oxet, as long as the person decides it.
- No AI ships with Oxet. Connecting a tool is something people turn on.
- Whatever is hidden can always be added back.
- Nothing in the app, the repo or on GitHub says it was made with an AI tool or by an AI company. AI tools are named only where people need to know they can connect them.
- People can remove items from the context menu, and add their own commands to it.
- If something would use too much RAM, the user is told before it is dropped from the plan.
- Nobody is held back by someone else's PC. Slower PCs get a light app by default, and faster PCs can turn on heavier features. In practice:
  - Heavy features are separate, off by default, and cost nothing while off.
  - Oxet says what a heavy feature costs before it is turned on, then respects the choice. It never blocks a feature because a PC looks slow.
  - A feature is not left out only because some PCs cannot run it well.

Everything below that is not in this list is a proposal, open to correction.

## Approaches considered

For Performance, where a PC can have several disks, network adapters and GPUs:

1. **Set once per type.** Every disk always looks the same. Simple, but people cannot treat one disk differently.
2. **Every device set up separately.** Full freedom, but someone with four disks has to do everything four times.
3. **Shared, with exceptions (chosen).** A change applies to every device of that type, unless the person chooses "Only this device". It has the freedom of 2 with the effort of 1.

The user asked for as much freedom as possible. Option 3 is the way of building that proposed here.

## Where the tabs go

Each layout has a **Tabs position**: Left (default), Right, Top or Bottom. It can be changed from the Customize bar, by right-clicking an empty part of the tab bar, or in Settings > Layouts.

- **Left and Right** look like today's sidebar. In windows narrower than 1120 it shows only icons, as today.
- **Top and Bottom** are one row: tabs first, then the layout switcher and Settings at the far end. The tabs scroll sideways if they run out of room; Settings never scrolls away.
- **Tab style:** Icons and text (default), Icons only, or Text only. Icons have tooltips. In a narrow window, a left or right sidebar still shows only icons, except with Text only, where it stays wide.
- The Oxet logo, the "MONITOR" label and the shortcut hints are parts too, so they can be hidden. The label and hints appear only in a wide sidebar.
- The switcher position called "Sidebar" becomes **With the tabs**, and follows the tabs wherever they go. The other two positions are unchanged.

```text
Bottom, icons and text:
+--------------------------------------------------+
| Processes            [Search]        [End task]  |
| ...                                              |
+--------------------------------------------------+
| Processes  Performance  Details     Gaming v  (S)|
+--------------------------------------------------+
```

## Performance

**Device list**

- Position: Automatic (default), Left, Right, Top or Bottom. Automatic is what happens today: on the left, or on top in narrow windows.
- Any device can be hidden or moved, for example an adapter nobody uses. Right-clicking one offers **Hide**, **Hide all disks** (or adapters, or GPUs) and **Customize...**.
- A device plugged in later appears by itself after the others of its type, unless that whole type is hidden.
- Adapters that Oxet leaves out today stay out by default and are listed under the **+** of the device list. The **Show all adapters** button still shows them all at once, except those the person hid.

**Device page**

- The page is a list of sections: Heading, Main graph, Extra graphs, Numbers. Each can be hidden and moved up or down. Extra graphs are the per-core graphs, Read and Write, Send and Receive, or Dedicated and Shared RAM. For RAM, the section is the usage bar.
- Each number, such as Speed, Up time or Model, can be hidden and moved, and so can each extra graph. Per-core graphs are one part, because their number depends on the processor.
- Graphs can be Small, Medium (default) or Large.
- A change applies to all devices of that type. The Customize bar has a switch: **All disks** (default) or **Only this disk**.
  - The first change made with "Only this disk" copies the shared setup for that disk. From then on it no longer follows the shared one.
  - **Use the shared setup** removes the exception. Undo covers all of it.
- CPU and RAM have one device each, so the switch is not shown there.

**View all** shows the same devices in the same order. Tab view, View all, Show all adapters and Pause are toolbar parts that can be hidden and moved.

## Details

- All 18 columns can be hidden, moved, resized and added back.
- The search box and process count are toolbar parts. Processes, Details and Services share one search box.
- The right-click menu gets its own list of items, separate from Processes. It starts with the same items as today, and people can add their own commands.

## Services

- The five columns (Name, PID, Description, Status, Group) can be hidden, moved, resized and added back.
- The search box and the Start, Stop, Restart and Open Services buttons are toolbar parts.

## What cannot be removed

Only what is needed to stay safe and find the way back. Trying shows a short message explaining why.

- Settings, wherever the tabs are.
- The last tab.
- On Processes, the last of Name, Process name and PID (as today). On Details, the last of Name and PID. On Services, Name.
- The last device in the list. If that device is unplugged, the page says "No devices to show" with a **Customize** button.

A device page may be left empty. It then shows a **Customize** button.

These existing rules now apply on every page:

- A hidden search box comes back when someone types or presses Ctrl+F.
- Hiding the sorted column moves the sorting to CPU, or to the first column.
- While paused, a **Resume** button always shows.
- Nothing runs while customizing: Start, Stop and Restart select instead of acting.

## Customize mode on these pages

It works as on Processes: × removes, dragging moves within the same area, and Undo, Reset and Done do the same as before. Each area with something hidden has its own **+**, which lists only what belongs there. Right-clicking a spot, in or out of Customize mode, adds something at that spot. The keyboard works the same way, and everything new can be done without a mouse.

The page contents can be clicked while customizing, so the layer that blocks them today goes away.

## Saving and updates

- All of this belongs to the layout, so Gaming can have tabs at the bottom while Full keeps the sidebar.
- Details sorting and Tab view / View all move from shared settings into each layout. On the first start, today's choices are copied into every layout. "Show all adapters" moves the same way.
- **Layouts that already exist look the same after the update**, including edited ones and ones people made. A saved layout that has nothing about these pages gets today's look, never an empty page, and is not reported as damaged.
- Full, Simple and Gaming all start with today's look for these pages.
- Devices are remembered by an identity that survives a restart where Windows gives one. If Windows starts calling a device something else, it shows up as a new device with the shared setup. Settings for a device that is missing are kept.
- Opening a layout from this version in v0.2.0 works, but v0.2.0 drops the new settings when it saves.

## Bringing things back

Built-in parts are only ever hidden, never deleted. There are always several ways back:

- **Undo**, right after hiding something and all through Customize mode.
- The **+** of each area and **Add here** in its right-click menu, which list everything hidden there.
- **Settings > Layouts > Hidden parts**, a searchable list of everything hidden in this layout, on every page, each with **Add back**. It works even if the page itself is hidden, and adds the page back too when that is needed.
- **Reset layout** and **Restore built-in layouts**, as today.

A part that is added back returns with the width and size it had. Right-clicking in a table always offers **Customize...**, even if every menu item is hidden.

## Your own commands

People can add their own items to the right-click menus of Processes and Details, and to the toolbars of those two pages. **+ > New command...** asks for:

- a name of 1 to 30 characters
- the program to run, and optionally its options and start folder
- optionally, **Ask before running** and **Run as administrator**

The options can use `{pid}`, `{name}`, `{path}` and `{folder}`, which are filled in from the selected process. For a group, that is its main process. A live preview shows exactly what would run.

- Commands are kept in one list for the whole app, in their own file. A layout only says where a command is shown. Sharing a layout therefore never shares a command.
- **×** hides a command, like any other part. **Delete command** removes it for good, and asks first.
- A command the layout mentions but that does not exist on this PC is skipped.

**Safety:**

- Programs choose their own names and paths, so these are handed over as separate values and never pasted into a command line for a shell to read. Batch files can only use `{pid}`.
- Before running, Oxet checks that the PID still belongs to the same process.
- Commands run with normal rights, even when Oxet itself runs as administrator. One marked **Run as administrator** always shows the full command and asks, every time. Otherwise another program could edit the file and gain administrator rights through Oxet.
- Nothing runs in Customize mode.

## Let AI tools customize Oxet

**How it connects.** OpenCode, Claude Code and DeepSeek Harness can all start a local helper and talk to it through MCP, an open standard for connecting AI tools. Oxet adds one such helper, so there is nothing to build per tool. (DeepSeek Harness is a developer preview, and sources differ on whether MCP is built in or a plugin, so it must be tried for real.)

- The helper is Oxet's own program started with `--mcp`. The AI tool starts it and it ends with the tool. It passes requests to the running Oxet on the same PC, for the same Windows user only. Nothing is opened to the network.
- **Settings > AI tools > Let AI tools customize Oxet** is off by default. While it is off, nothing listens and every request is refused.
- When it is on, Settings shows copy-ready setup steps for OpenCode, Claude Code, DeepSeek Harness and "Any other tool".

**What a tool can do:** see the list of parts with a short description of each, read the layouts, create, change, rename and switch layouts, and change the theme.

**What it cannot do:** end or change processes, control services, run commands, change other settings, delete a layout, or see what is running. Disks and adapters are given to it as "Disk 0" or "Network 1". Their real names are a separate choice, off by default.

**The person stays in charge:**

- Changes appear straight away, with a notice such as "Claude Code changed Gaming" and **Undo**. The name comes from the tool, so it is only shown, never trusted.
- One request is one Undo step. Settings also keeps each layout as it was before the last AI session, so it can be restored later.
- A tool may suggest a command. It is stored as "Waiting for your OK" and appears nowhere until the person has seen the full command and approved it. Editing an approved command through a tool needs approval again.
- Everything goes through the same rules as Customize mode. Unknown parts are ignored, and a broken request changes nothing and gets an explanation the AI can act on.

## Doing less work

- GPU counters are collected only if a shown Processes column, a shown GPU on Performance, or something else visible needs them. Hiding all GPUs therefore stops them.
- Details fields are collected only if a shown column needs them. This is the most expensive group today, about 43 ms per refresh, so it is split by column where that saves measurable time.
- Hidden is never shown as 0, as before.

## Bugs fixed along the way

First, because the wrong program could be closed:

1. **Process trees:** a process counts as a child only if it started after its parent. If either start time is unknown, it is left out of the tree. This applies to ending a tree and to grouping.
2. **Identity check:** if Windows does not give a start time, Oxet does not end the process and says why, instead of skipping the check. The message suggests running as administrator if Oxet is not already.

Then the rest:

3. "[System Process]" no longer shows the RAM of all programs together.
4. One layout that cannot be saved no longer stops the others.
5. Keyboard focus scrolls to the selected part, so nothing off screen can be removed.
6. The highlighted item in the list of things to add stays in view.
7. The switcher next to the title works on every page while customizing.
8. Clicking a column edge without dragging adds no Undo step.
9. Every part added by an update gets its "New" label.
10. Two layouts can no longer have the same name after a file is repaired by hand.

## Constraints

- Windows 10 and 11 x64, GPUI, no new heavy dependencies, no telemetry, no network use.
- Parts, commands and the AI connection must cost next to nothing. With the AI switch off, the cost should be too small to measure. The helper's own RAM is measured and shown in the docs.
- If anything planned here turns out to need noticeably more RAM, stop and ask the user before removing or shrinking it.
- `tm-core` stays free of Windows and interface code.
- Works at 840 by 580 with the tabs on any side, in both Dark and Light themes.

## Done when

- Everything above can be hidden, moved, added back, undone and reset, by mouse and by keyboard.
- Tests cover: loading v0.2.0 layouts unchanged, the rules under "What cannot be removed", shared setups and exceptions, devices appearing and disappearing, adding back every single part in the list, commands with hostile process names, AI requests being refused when the switch is off, broken requests changing nothing, unapproved commands never running, and bugs 1, 2, 4, 8, 9 and 10. The others are checked in the running app.
- No process or service action can run while customizing.
- RAM and CPU use are measured against v0.2.0 and recorded in `docs/measurements`. Full is no heavier than v0.2.0 beyond normal variation.
- It has been tried as administrator, because hiding and showing columns starts and stops network tracking, and because own commands must still run with normal rights.
- OpenCode, Claude Code and DeepSeek Harness have each really been connected and used to change a layout. Any that cannot be tried is named.

## Left to the builder

- How page parts and per-device setups are stored, within the rules above.
- Which Windows identity to use for each kind of device.
- Spacing, icons and wording that follow the app's existing style.
- The build order. A sensible one is bugs 1 and 2, then the parts list and saving, Details and Services, the tab bar, Performance, Hidden parts, own commands, the AI connection, collecting less, and the remaining bugs.
