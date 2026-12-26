# ADR 0005: Files and AI tools

**Status:** Accepted

## Problem

Oxet can be customized in many ways, and some people would rather describe what they want than set it up by hand. Many of them already use an AI tool. Oxet should work with the one they have, without shipping an AI model, without opening the PC to the network, and without a way for a tool to do something the person did not agree to.

## Decision

Oxet's JSON files are the way in, for people and for tools.

- **Oxet loads changes made outside it** when **Settings > Files and AI tools > Load changes made outside Oxet** is on. It is off at first.
- **A skill** teaches AI tools the files: a text, and a schema with every part Oxet can show. Oxet writes both from the same description that checks the files, so they always fit the version.
- **Windows reports changes** in the folder. A thread waits for that and does nothing else. It only exists while the switch is on.

## How a change is found

Oxet remembers the text of each file as it last read or wrote it. A file with another text was changed by someone else. It never writes over such a file before looking at it. The texts are also in `last-saved.json`, so the same comparison at the next start finds changes made while Oxet was closed, with the same checks, notice and Undo.

- A change is checked with the rules of Customize mode, on a copy. If something in a file cannot be used, nothing in that file is.
- What a file leaves out stays as it is. For a new layout, it is as in Full.
- The result is in a notice, and in `last-change.json` for the tool.

## The person stays in charge

- Everything that changed at one moment is one notice and one Undo. Undo takes back only that, and is not offered once the person has changed the same thing.
- Before the first change, Oxet copies the layouts to `before-change`. Changes that follow within an hour of each other keep that copy. **Restore layouts** brings back single ones or all of them.
- While someone is customizing, or has a menu or dialog open, Oxet waits. Nothing moves under the pointer. If they changed the same layout, theirs stays.
- Deleting a layout file does not delete the layout.
- A file with a mistake is never lost. If the person changes that layout in Oxet, the file is moved aside first.

## Commands

A command that was added or changed outside waits for the person's OK, and is in no menu until then. Each approved command is saved with a fingerprint of its text, and without the right one it waits again. Programs and folders on other computers are refused, and so are hidden characters.

The fingerprint stops mistakes, and tools that do what they should not. A program that wants to do harm could work it out, but it already runs as this user and gains nothing: commands run with normal rights, and one that needs an administrator always shows the full command and asks.

## Rejected

- **The Model Context Protocol (MCP):** it was built first and worked, but it needed a setup step for each tool, a program that the tool starts, and a private connection between the two. It was replaced before it was released. Files do the same with less, also help people without an AI tool, and make layouts easy to share. What is lost: Oxet does not know which tool made a change, and tools that cannot edit files are left out.
- **A folder for requests that Oxet carries out:** a second format to learn, of no use to people.
- **A local web server:** other programs and web pages could reach it, and it needs keys to be safe.
