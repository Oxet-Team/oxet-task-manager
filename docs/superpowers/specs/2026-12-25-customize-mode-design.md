# Customize mode and layouts: design

- **Status:** Approved 2026-12-25
- **Date:** 2026-12-25
- **Issues:** #3 (Customize mode), #4 (movable columns), #5 (name, PID and command line columns), #6 (RAM). #16 (import and export) builds on this later. #3 stays open afterwards, because the contents of Performance, Details and Services come next.
- **Mockup:** [2026-12-25-customize-mode-mockup.html](2026-12-25-customize-mode-mockup.html). Where it differs from this document, this document wins.

## Why

Oxet should be a direct replacement for Windows Task Manager: lighter, faster and better overall. Part of "better" is that people can change, move or remove anything they like without digging through a long settings page.

This is the first project on the roadmap because columns, toolbar buttons and tabs are currently fixed in the code. Everything added later should be customizable from the day it ships.

## Goals

- Change the real interface in place: hide, move and add back parts.
- Keep several named layouts and switch between them quickly.
- Make every future part customizable without special work.
- Do less work when less is shown.
- Add the Software name, Process name, PID, Command line and two RAM columns.

## Not part of this project

- Customizing what is inside the Performance, Details and Services tabs. That comes next, using the same parts list.
- Colors (#15), keyboard shortcuts (#13), import and export (#16), the compact toolbar (#12), and other new columns (#7, #8, #9).
- Free-form panels that can be resized or placed anywhere.

## This would be a failure if

- Someone can lock themselves out of Settings or out of undoing a change.
- Someone ends the wrong process because of a customized layout, or ends one by accident while customizing.
- An update breaks or silently rearranges a layout someone made.
- Private working set goes above the project's 50 MB limit.

## Approaches considered

1. **Shared parts list (chosen by the user).** Every tab, column, button and menu item is registered once. A layout is an ordered list of the parts to show. New parts are customizable automatically. It costs more work up front, because the Processes table, toolbar, menu and sidebar must be reworked first.
2. **Simple switches.** Add show/hide and order settings to each existing part. Fastest to a first result, but each new feature needs its own customization code, and much of it would be redone.
3. **Free-form panels.** Drag and resize anything anywhere. Most freedom, but by far the biggest build and the most risk to staying lightweight. It could be built on the parts list later.

## What the user decided

- Several named layouts from the start, such as Simple and Gaming, with a switcher.
- The switcher is in the sidebar by default. People can move it next to the page title or to tabs along the top.
- The shared parts list.
- People can customize or remove anything, everywhere, without hurting the experience.

Everything below that is not in this list is a proposal, open to correction.

## Layouts

A layout covers the whole app. It holds:

- which tabs are shown, and their order
- which Processes columns are shown, their order, widths and sorting
- which Processes toolbar parts are shown, and their order
- which Processes context menu items are shown, and their order

Theme, refresh rate, window size and Details sorting stay shared by all layouts.

| Built-in layout | Tabs | Columns | Toolbar |
|---|---|---|---|
| Full (first active) | All | Name, Status, Publisher, PID, CPU, RAM, Disk, Network, GPU | Everything |
| Simple | Processes, Performance | Name, CPU, RAM | Search, End task |
| Gaming | Processes, Performance | Name, CPU, GPU, RAM | Search, End task, Efficiency mode |

All three start with the full context menu.

- Built-in layouts can be edited, renamed and deleted. Settings has **Restore built-in layouts**, which brings back missing ones and leaves the rest alone.
- **New layout from this one** copies the current layout, names it "My layout", and opens Customize mode with the name selected.
- Names are 1 to 30 characters and unique, ignoring upper and lower case.
- The last remaining layout cannot be deleted. Deleting the current layout switches to the next one in order, or the previous one if it was last.
- **Settings > Layouts** lists every layout. Drag them, or use Move up and Move down, to change their order in the switcher.
- If the open tab is not in the layout being switched to, the first tab of that layout opens.

## Switching

**Settings > Layouts > Switcher position** offers Sidebar (default), Next to title and Tabs along the top. It applies to the whole app, not per layout.

- **Sidebar:** `Layout: Full` sits above Settings and opens a menu. In narrow windows, where the sidebar shows only icons, it is an icon with a tooltip.
- **Next to title:** a small menu beside the title of every page.
- **Tabs along the top:** one tab per layout, plus **+** and **Customize**. The row scrolls sideways when it runs out of room.

The menu lists the layouts with the current one ticked, then **New layout from this one** and **Customize...**.

## Customize mode

It can be opened from the switcher, from Settings, or by right-clicking a column heading, tab, toolbar button or process.

Outside Customize mode, right-clicking a column heading, tab or toolbar button offers **Hide** and **Customize...**. Hiding something this way shows a short notice with an **Undo** button. Right-clicking a process still opens the normal process menu, with **Customize...** as its last item.

```text
Customizing [Gaming   ] [+ Add]          [Undo] [Reset] [Delete layout] [Done]
Processes         [Search ×]             [End task ×] [Efficiency mode ×]
[⠿ Name ×] [⠿ CPU ×] [⠿ GPU ×] [⠿ RAM ×]
```

- **×** removes a part. Dragging moves it within its own area, with a line showing where it will land.
- **+ Add** lists what is not shown, grouped into Columns, Toolbar, Menu items and Tabs. An added part goes to the end of its area.
- Right-clicking a process in Customize mode opens the process menu in an editable form. This is the Processes menu only. The Details tab has its own menu, which stays as it is and does not change when the Processes menu is customized.
- Changes apply and save straight away. **Undo** steps back through everything since Customize mode opened, in every layout, including creating, renaming and deleting layouts. If a step belongs to another layout, Undo switches to it. **Done**, Esc or closing Oxet ends that history and makes deletions final.
- **Reset** returns a built-in layout to its original form, and any other layout to how it was when created. Reset can be undone.
- Column width and sort changes made outside Customize mode also save to the current layout, as they do today.
- Switching layout while customizing keeps Customize mode open and keeps the undo history.

**Nothing destructive runs in Customize mode.** Toolbar buttons and menu items select instead of acting, Delete removes the selected part instead of ending a task, and typing does not search. Live numbers keep updating.

**Keyboard:** Ctrl+E opens Customize mode. Tab and Shift+Tab move between parts, arrow keys move the selected part, Delete removes it, Ctrl+Z undoes, Esc finishes. Controls have accessible names.

On Performance, Details and Services, only the sidebar tabs are editable in this project. The Customize bar says so in one short line.

## What cannot be removed

- Settings. It always offers the layout list, the switcher position and **Customize current layout**.
- The last tab.
- The last of Name, Process name and PID, so rows can always be told apart.

Trying shows a short message explaining why.

Side effects of hiding something:

- **Sorted column:** sorting moves to CPU if it is shown, otherwise to the first column.
- **Search box:** it reappears when someone types or presses Ctrl+F, and goes away when cleared. A search can never filter the list invisibly.
- **Tab:** its Ctrl+number shortcut does nothing. Shortcuts stay tied to the same tab, whatever the order. **Open in Details** is not offered while Details is hidden.
- **Toolbar button or menu item:** if it has a keyboard shortcut, that still works, with the same confirmation as today. Run new task and Pause have no shortcut yet, so hiding them removes them until they are added back (#13 will help).
- **Pause:** while Oxet is paused, a **Resume** button always shows, even in layouts without Pause, so nobody is stuck with frozen numbers.
- **Network column:** the "Network: activate" button is hidden too. It is a toolbar part and otherwise appears only when needed.
- **Menu dividers:** placed automatically between related items, never doubled or left at an edge.

## New and changed columns

| Column | Shows | When missing |
|---|---|---|
| Name | The software's own description, such as "Windows Explorer" | Process name |
| Process name | `explorer.exe` | Always available |
| PID | Process ID | Always available |
| Command line | The full command on one line, cut off with "..." and shown in full on hover | "-" |
| RAM | Private working set, the same number as today's Memory column | As today |
| RAM (full) | Full working set | "-", including when Windows denies access. Today that case is stored as 0 |

- A group row shows its main process's PID, process name and command line, because that process has no row of its own. RAM (full) is added up like RAM. Shared memory can be counted more than once, so its tooltip says the total is approximate.
- Programs choose their own description, so a harmful one can call itself "Windows Explorer". Confirmations for ending a task therefore always show real process names and PIDs: one process shows both, while a group or process tree shows its main process and a scrollable list of everything that will end. Hovering over Name shows the process name and PID in every layout. If someone has turned confirmations off, that choice is respected, and the message afterwards names the real process. Grouping and Windows-process detection keep using the real process name and path, never the description.
- Search matches the software name and process name, plus publisher and PID as today.
- Command lines can contain passwords, so no built-in layout shows that column.
- Details keeps the process name in its Name column.
- "Memory" becomes "RAM" everywhere people see it, including the dedicated and shared GPU figures, `--dump` and the README. Saved settings that use the word internally keep working.

## Doing less work

Today nearly everything is collected on every refresh, whatever is visible. Each part will declare the data it needs, and the collector will gather only what the current layout can show.

- A tab counts as shown when it is in the layout, even if it is not open. Performance graphs therefore keep their history.
- The process list, names, CPU and what is needed to end a task safely are always collected.
- Candidates to skip are the service list, per-process network tracking, GPU counters, private RAM counters, and the Details-only fields.
- After a switch or an added part, missing values show "..." until they arrive, normally within two refreshes. Graphs that were not being collected start empty. A value is never shown as 0, or replaced by a different measurement, because it was not collected. The collected data therefore needs a real "not collected" state. In particular, private RAM currently falls back to the full figure when its counter is missing, and that must not happen when Oxet skips the counter on purpose.
- The process Details window and **Copy details** say "Not collected in this layout" for such values.

## Saving and updates

- Each layout is its own file in `%LOCALAPPDATA%\Oxet\Task Manager\layouts`, which makes sharing simple later. The active layout, layout order and switcher position are saved with the other settings.
- Parts are saved by a permanent name, never by position.
- On the first start after updating, the user's current column widths and sorting carry over into Full.
- A new part from a later update appears under **+ Add**, marked "New". Each part names the built-in layouts it belongs to, so Simple stays simple. It is added automatically only to those, and only if the user has never edited them. Changing only widths or sorting does not count as editing.
- A part name that Oxet does not recognize is ignored but kept in the file.
- A damaged file is skipped, left untouched on disk and reported once. If no layout can be loaded, Full is used.
- An interrupted save must not damage the previous version.
- Settings has three ways back. The two that overwrite changes ask first, because Undo does not cover them:
  - **Restore built-in layouts** only brings back missing ones and changes nothing else.
  - **Reset layout** returns the current layout to its original form, including hidden and moved parts. It also resets Details sorting, as today.
  - **Reset all settings** returns Full, Simple and Gaming to their original form, along with the switcher position and other settings. Layouts the user made are kept.

## Constraints

- Windows 10 and 11 x64, using the existing GPUI interface with no new heavy dependencies.
- Process and system calls stay in `tm-win`, windows and controls in `tm-ui`, and `tm-core` stays free of both.
- Private working set stays under 50 MB. The current baseline is about 25 MB.
- No telemetry, and nothing in this project uses the network.
- It works at the smallest window size (840 by 580) and in both Dark and Light themes.

## Done when

- Every part listed above can be hidden, moved, added back, undone and reset, by mouse and by keyboard.
- Layouts, their order and the switcher position survive a restart and an update from v0.1.1.
- The rules under "What cannot be removed" and "Saving and updates" have automated tests.
- No action can run on a process while customizing.
- Private working set and CPU use for Full, Simple and Gaming are measured against v0.1.1 and recorded in `docs/measurements`. Full is no heavier than v0.1.1 beyond normal variation, and Simple with only the Processes tab is measurably lighter than Full.

## Left to the builder

- How the parts list is structured in code and where it lives, within the constraints above. New code should go in its own files, because the main interface file is already over 7,000 lines.
- The file format details, and how saves are made safe.
- Exactly which data can be skipped cheaply. If skipping something saves nothing measurable, keep collecting it.
- Spacing, icons and animation, following the app's existing style and the mockup shown during design.
- The build order. A sensible one is movable columns, new columns, layouts and switcher, Customize mode, then collecting less.
