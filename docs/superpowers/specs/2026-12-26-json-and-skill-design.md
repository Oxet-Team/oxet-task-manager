# JSON files and a skill instead of MCP

**Status:** approved on 26 December 2026 and built. Replaces "Let AI tools customize Oxet" in [the earlier design](2026-12-25-customize-everything-design.md), before 0.3.0 is released.

**Changed while building:**

- The IDs of devices contain their models. So `this-pc.json` only lists names such as "Disk 0", and layouts can use those.
- DeepSeek Harness reads the shared `.agents\skills` folder, by its own readme, so it needs no folder of its own.
- Oxet also stops at 200 files in the folder, and says so.

## Why

Oxet already saves layouts as JSON. If those files can be edited from outside, then an AI tool, a person with a text editor and a friend who sends a layout all use the same thing. An AI tool then needs no connection to Oxet, only a skill: a short text file that teaches it the files.

MCP was never released, so nobody loses it.

## Goals

- Change a layout in its file, and see it in the open Oxet at once.
- A mistake in a file never breaks Oxet, never loses a layout, and is explained.
- The person stays in charge: off until turned on, Undo, Restore, and a command only runs after they approve it.
- No cost while it is off, and nothing measurable while it is on.

## Not part of this

- Import and export buttons (#16), own colors (#15) and a command line. The files make them easier later.
- AI tools that cannot edit files.

## Ways to build it

| Way | Good | Bad |
|---|---|---|
| **1. Edit the layout files themselves** (chosen) | One format for tools, people and sharing. Also works while Oxet is closed. | Oxet must handle files that change under it. |
| 2. A folder for requests, which Oxet carries out | Oxet stays the only one that writes layouts. | A second format to learn, and no use for people or sharing. |
| 3. Edit the files, and a program that checks them first | Mistakes are found before saving. | A command line, which is planned for later. |

## The files

All in `%LOCALAPPDATA%\Oxet\Task Manager`.

| File | Who changes it | What for |
|---|---|---|
| `layouts\<name>.json` | Anyone | One layout each. A new file is a new layout. |
| `settings.json` (new) | Anyone | The theme and which layout is open. Moves out of `ui-state.json`. |
| `commands.json` | Anyone, but see below | Own commands |
| `this-pc.json` (new) | Oxet | The IDs of the disks, adapters and GPUs, as "Disk 0" or "Network 1", never their real names |
| `last-change.json` (new) | Oxet | Whether the last change from outside worked, and if not, why |

A new layout can be short. Oxet fills in what is missing:

```json
{
  "version": 1,
  "name": "Stream",
  "content": {
    "tabs": ["processes", "performance"],
    "columns": ["name", "cpu", "gpu", "ram"]
  }
}
```

## What happens when a file changes

1. Windows tells Oxet. Oxet does not keep looking, so waiting costs nothing.
2. Oxet waits until the file is completely written, then checks it with the rules of Customize mode.
3. **It is fine:** the layout changes, and a notice says "Gaming was changed outside Oxet" with **Undo**.
4. **It has a mistake:** the layout stays as it was. The notice and `last-change.json` say what is wrong, such as `Line 9: "columns" has no part called "gpus". Did you mean "gpu"?`

| Special case | What Oxet does |
|---|---|
| The person is customizing, or has a menu or dialog open | Waits, and applies it afterwards |
| The person changed the same layout meanwhile | Theirs stays, and `last-change.json` says so |
| A layout file is deleted | Writes it back. Layouts are only deleted in Oxet. |
| A file has a mistake and the person then changes that layout in Oxet | Keeps the broken file under another name |
| Several files change together | One notice and one Undo |
| Oxet is closed | Reads the files at the next start, with the same checks and the same notice |

Before the first change of a round, Oxet copies the layouts, as it does now. **Restore layouts** brings back single ones or all of them.

## Commands

A command that comes from outside, or was changed outside, waits for the person's OK. It is in no menu until they have seen it in full and approved it.

For this, Oxet saves a fingerprint of what the person approved with each command. If the two do not match, the command waits again. This stops an AI tool that does what it should not, and mistakes. It cannot stop a harmful program that already runs as this user, and nothing in these files could. Commands marked **Run as administrator** still ask every time.

## The skill

A folder called `oxet` with two files, both written by Oxet from its own list of parts, so they always match the version:

- **`SKILL.md`**: where the files are, how to change a layout, to read `last-change.json` afterwards, what not to touch, and a few examples.
- **`layout.schema.json`**: every part with a short description. Text editors can use it too.

**Settings > AI tools > Add the skill** shows the folders first and only writes after a click:

| Folder | For |
|---|---|
| `~\.agents\skills\oxet` | OpenCode, and other tools that share this folder |
| `~\.claude\skills\oxet` | Claude Code |
| To be tested first | DeepSeek Harness. Its guides disagree about the folder. |

Oxet only ever changes or removes its own `oxet` folder. After an update it renews the skill where it was added.

## Settings

**AI tools** keeps its place and gets simpler:

- **Load changes made outside Oxet**: off at first. While it is off, Oxet does not watch the files, and reads them only when it starts, as it always did.
- **Add the skill** / **Remove the skill**
- **Open the folder**
- **Waiting for your OK** and **Restore layouts**, as now

## What goes away

The `tm-mcp` crate, `--mcp`, the pipe for AI tools, the setup steps per tool, and the switch for sharing device names.

## What changes for safety

| | MCP | JSON and a skill |
|---|---|---|
| Changing layouts and the theme | Yes | Yes |
| Deleting layouts | No | No, Oxet writes them back |
| Seeing what is running | No | Oxet writes nothing about it into these files |
| Running a command | No, only suggest | No, only suggest |
| Who made a change | The tool gave its name | Not known, so the notice says "outside Oxet" |

An AI tool that can edit files can also do other things on the PC. That depends on the tool and what its user allows, not on Oxet, and the guide will say so.

## Also in this pull request

On PCs where everything runs as administrator, own commands run after showing the full command each time, as decided on 26 December 2026.

## Done when

- [ ] Every row in the tables above has a test.
- [ ] In the real app: a change, a mistake, a new layout, a suggested command, Undo and Restore work, also when a text editor saves the file.
- [ ] CPU, RAM and the size of the program are measured with the switch off and on, and none is higher than with MCP.
- [ ] The skill is found by OpenCode and DeepSeek Harness. Changing a layout with a real model is tried once the person allows using their accounts.
- [ ] README, guide, ADR 0005 and the text of the pull request describe the new way.
