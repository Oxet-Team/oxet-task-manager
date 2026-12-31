<div align="center">

<img src="docs/images/logo.svg" width="112" alt="Oxet logo">

# Oxet Task Manager

**A light, native task manager for Windows that you can rearrange completely.**

[![CI](https://github.com/Oxet-Team/oxet-task-manager/actions/workflows/ci.yml/badge.svg)](https://github.com/Oxet-Team/oxet-task-manager/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Oxet-Team/oxet-task-manager?include_prereleases&color=e05a2b)](https://github.com/Oxet-Team/oxet-task-manager/releases)
![Windows 10 and 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078d4)
![Rust](https://img.shields.io/badge/Rust-native-b7410e)
[![License](https://img.shields.io/badge/license-MIT%20or%20Apache--2.0-blue)](#license)

[**Download**](https://github.com/Oxet-Team/oxet-task-manager/releases) ·
[**Docs**](docs/README.md) ·
[**Customize**](#make-it-yours) ·
[**AI tools**](#ai-tools-if-you-want-them) ·
[**Build it**](#build-it-yourself)

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/images/processes-light.png">
  <img src="docs/images/processes-dark.png" alt="The Processes tab, with apps, background processes and Windows processes, and columns for CPU, RAM, disk, network and GPU">
</picture>

</div>

> [!NOTE]
> Oxet is a **public preview**. The downloads are not signed yet, so Windows SmartScreen may warn you. Only download it from the [official releases](https://github.com/Oxet-Team/oxet-task-manager/releases).

## What you get

| Oxet is | What that means |
|---|---|
| 🪶 **Light** | About 30 MB of RAM. No web page inside, no telemetry, nothing left running after you close it. |
| 🧩 **Yours to change** | Move, hide and add back tabs, columns, buttons, menu items, graphs and numbers. |
| 📊 **Complete** | CPU, RAM, disk, network and GPU for every process, plus every disk, adapter and GPU in your PC. |
| 🛠️ **Extendable** | Put any program in the right-click menu or the toolbar. |
| 🛡️ **Careful** | Asks before it ends something, and never ends a process Windows needs. |
| 🎨 **Good-looking** | Dark, light or like Windows. The logo follows your accent color. |

## Make it yours

Press <kbd>Ctrl</kbd>+<kbd>E</kbd>. Drag parts to move them, press **×** to remove them, and press **+** to bring them back.

![Customize mode: two columns are removed, GPU is dragged to the front, PID is added back, and the tabs move to the right side](docs/images/customize.gif)

Nothing is gone for good: **Settings > Hidden parts** lists everything you hid, with a way back for each part. More in [Customize mode](docs/README.md#customize-mode).

### Layouts

Keep several setups and switch between them. Oxet starts with three, and you can add your own.

| Simple | Gaming |
|---|---|
| ![The Simple layout with only CPU and RAM](docs/images/layout-simple.png) | ![The Gaming layout with CPU, GPU and RAM](docs/images/layout-gaming.png) |
| Only what most people need | CPU, GPU and RAM, and nothing else |

A layout that shows less also collects less, so a small one is lighter on your PC.

Made one you like? **Export** it, send the file to a friend, and they **Import** it. Colors, shortcuts, commands and settings can go along: you tick what goes into the file, and they tick what they want from it. More in [Export and import](docs/README.md#export-and-import).

## Performance

![The Performance tab with a CPU graph, one small graph per core, and a list of the disks, network adapter and GPU](docs/images/performance.png)

| Device | What it shows |
|---|---|
| **CPU** | Use, speed, every core, processes, threads, uptime |
| **RAM** | In use, available, cached, committed, and what it is made of |
| **Disks** | Active time, reading and writing, type, model, free space |
| **Network** | Sending, receiving, link speed, for each adapter |
| **GPUs** | Use, dedicated and shared memory, driver |

## Your own commands

<img src="docs/images/own-command.png" width="620" alt="The New command dialog. It scans the selected program with Windows Defender and shows exactly what will run.">

Add a program once and use it on any process. This one scans the selected program with Windows Defender. Before you save it, Oxet shows exactly what will run. See [Your own commands](docs/README.md#your-own-commands).

## AI tools, if you want them

Every layout is a small JSON file. Change it in a text editor, or let an AI tool do it. The open Oxet shows the change at once.

![A file is changed outside Oxet: five columns are gone and the tabs are at the bottom. Undo brings everything back](docs/images/ai-tool.gif)

Oxet comes with no AI. If you already use a tool such as OpenCode, Claude Code or DeepSeek Harness, **Settings > Files and AI tools** adds a skill that teaches it the files. Then ask it, for example: *"Make an Oxet layout for gaming with only CPU, GPU and RAM."*

| Good to know | |
|---|---|
| 🔌 **Off at first** | Oxet only loads changes from outside after you turn it on. |
| ↩️ **Undo** | Every change shows a notice with Undo, and Oxet keeps a copy from before. |
| 🧯 **Mistakes are safe** | A broken file changes nothing. Oxet says what is wrong and in which line. |
| ✋ **Commands wait** | A command from outside does nothing until you have seen it in full and approved it. |

See [Files and AI tools](docs/README.md#files-and-ai-tools).

## Install

| Download | For |
|---|---|
| **`OxetTaskManager-Setup-…-x64.exe`** | Most people. Adds Oxet to the Start menu and can set up network use per app. |
| **`OxetTaskManager-…-x64-portable.zip`** | Running it from any folder. Keep the two programs in it together. |
| `SHA256SUMS.txt` | Checking that a download is complete and unchanged. |

**[Go to the downloads](https://github.com/Oxet-Team/oxet-task-manager/releases)**. After that, Oxet tells you when there is a new version. An update keeps your settings and layouts.

Want <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Esc</kbd> to open Oxet? Turn on **Settings > Integration > Replace Windows Task Manager**. You can turn it off again at any time.

## How light is it?

| | CPU of one core | RAM |
|---|---:|---:|
| **Full** layout | 4.1% | 28.1 MB |
| **Gaming** layout | 3.3% | 24.3 MB |
| Network helper, only while in use | – | 2.4 MB |

Measured on an AMD Ryzen 5 3400G with one update per second. RAM is the private working set, the same number Windows Task Manager shows. Here is [how it was measured](docs/measurements/customize-everything.md).

## Docs

| Page | What is in it |
|---|---|
| 📖 [**Guide**](docs/README.md) | Every tab, setting and shortcut |
| ⌨️ [**Keyboard shortcuts**](docs/README.md#keyboard-shortcuts) | All keys in one table |
| 🔢 [**What the numbers mean**](docs/README.md#what-the-numbers-mean) | How each value is measured |
| 🏗️ [**For developers**](docs/README.md#for-developers) | How the code is built up |
| 🗺️ [**Roadmap**](https://github.com/Oxet-Team/oxet-task-manager/issues/34) | What comes next |
| 🤝 [**Contributing**](CONTRIBUTING.md) | Rules for changes |
| 🔒 [**Security**](SECURITY.md) | How to report a problem privately |

## Build it yourself

You need Windows 10 or 11 (x64), [Rust](https://rustup.rs) and the Visual Studio Build Tools with **Desktop development with C++**.

```powershell
git clone https://github.com/Oxet-Team/oxet-task-manager
cd oxet-task-manager
cargo run --release --bin oxet-task-manager
```

## License

Your choice of the [MIT License](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE).
