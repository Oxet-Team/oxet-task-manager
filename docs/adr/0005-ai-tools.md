# ADR 0005: Letting AI tools customize Oxet

**Status:** Accepted

## Problem

Oxet can be customized in many ways, and some people would rather describe what they want than set it up by hand. Many of them already use an AI tool. Oxet should work with the one they have, without shipping an AI model, without opening the PC to the network, and without a way for a tool to do something the person did not agree to.

## Decision

Oxet speaks the Model Context Protocol (MCP), which these tools have in common.

- **The tool starts `oxet-task-manager.exe --mcp`** and talks to it on standard input and output. It opens no window and ends with the tool.
- **It passes each request to the open Oxet** through a named pipe. Oxet reads the request itself, applies it, and answers. Oxet is never started by a tool.
- **Off by default.** The pipe exists only while **Settings > AI tools > Let AI tools customize Oxet** is on. Turning it off ends open connections at once.
- **Two generations of MCP.** The version from July 2026 has no handshake; older ones start with `initialize`. Both are supported, because tools move at different speeds. The messages are written by hand on top of `serde_json`, so there is no new dependency.

## What a tool can do

Read the list of parts and the layouts, create, change, rename and open layouts, and set the theme. It can also suggest a command.

There is no request for anything else. Ending processes, controlling services, running commands, deleting layouts, changing other settings and reading what is running are not refused by a check that could be wrong; they do not exist.

- Requests use the same functions as Customize mode, on a copy. If one edit is impossible, nothing changes.
- A tool sees disks and adapters as "Disk 0" or "Network 1". Real names are a separate switch, off by default. Names of layouts and of the person's own commands are visible, because changing them needs a name.
- There are limits: 50 layouts, 20 waiting suggestions, 200 edits and 1 MB per request.

## The person stays in charge

- Every change shows a notice with the tool's name and **Undo**. The name is what the tool says about itself, so it is only shown, never trusted.
- One request is one undo step. Undo takes back only what the request changed, and is not offered once the person has changed the same thing.
- Before the first change, Oxet copies the layouts to `before-ai`. Changes that follow within an hour of each other belong to the same round and keep that copy, whichever tool makes them. **Restore layouts** brings back single ones or all of them. If the copy cannot be written, the change is refused.
- While someone is customizing, or has a menu or dialog open, requests that change something are refused. Nothing moves under the pointer.
- A suggested command is stored as waiting. It is no part of any menu and cannot be prepared to run. Only the dialog that shows it in full can approve it, and the keyboard starts on **Later** there. A suggestion that would change an approved command is a separate entry, so the approved one stays as it was. Hidden characters are refused, and shown as codes where they come from a process name, so the dialog shows what really runs. Programs and folders on other computers are refused.

## Safety of the pipe

- Its name contains the user's Windows ID and session, and only that user and SYSTEM may open it. Other computers are refused, and so are programs with reduced rights, such as the inside of a browser.
- Oxet creates it as the first instance, names the user as its owner and gives it the label of a normal program. The other side checks both before it says anything, so neither another user nor a program with reduced rights can pose as Oxet. This also holds when Oxet runs as administrator and the tool does not.
- Messages have a length limit, and both sides stop waiting after five seconds. A tool that asks nothing for a minute is let go and connects again when it needs to.

Any program that already runs as this user can connect while the switch is on. It gains nothing it could not do by editing the settings files, except that the person sees it happen.

## Rejected

- **A local web server:** other programs and web pages could reach it, and it needs keys to be safe.
- **Letting tools edit the layout files:** no undo, no rules, and no way to say what went wrong.
- **A separate program for the connection:** one more file to install and keep in step, for no benefit.
- **An MCP library:** pulls in an asynchronous runtime for eight small tools.
