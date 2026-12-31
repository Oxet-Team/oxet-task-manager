# ADR 0007: Updates from GitHub, signed with Oxet's own key

**Status:** Accepted

## Problem

Oxet could not say that a newer version exists. People had to look on GitHub and run each installer themselves, so most would stay on an old version. A program that installs new versions of itself is also a way in for others, and the installer is not signed for Windows.

## Decision

Oxet asks GitHub once a day while it is open, and downloads and checks a new version by itself. It installs only when someone presses **Update**.

- **Automatic** is the default. **Tell me** downloads nothing until someone says so. With **Off**, Oxet makes no requests by itself.
- **Stable and Beta channels.** **Stable** accepts only finished releases (`X.Y.Z` without the GitHub pre-release flag). **Beta** also accepts `-beta.N` pre-releases and moves onto `X.Y.Z` when the finished version ships. Both use the same installer, settings folder and signing key.
- **No background service.** Windows asks for an administrator at each update, because Oxet is in Program Files. That question only comes right after a click.
- **The installer does the work.** It starts as a normal program and asks for the administrator itself, so Oxet is still open and unchanged if someone says no. After a yes it closes Oxet, replaces it, and opens it again as the same user.
- **An update changes no choices.** The installer keeps the network helper as it is and adds no desktop icon.
- **The portable version** only shows a message with a link.
- **Nothing new inside.** Downloads use WinHTTP and the checks use CNG, which are part of Windows.

## What is sent

One request to `api.github.com` for the list of releases, and two to `github.com` for the signed text if there is a newer version. The installer comes from there too. GitHub sees the IP address and the name `Oxet-Task-Manager`, but no version, no cookies and nothing about the PC.

## Safety

Each release has `update.json` with the version, size and SHA-256 of its installer, and `update.json.sig`, a signature of that text (ECDSA, P-256). The public key is part of the program.

- Nothing in `update.json` is used before its signature is checked. The installer must match it exactly.
- The version is part of the signed text, so an old installer cannot be offered as a new one. Oxet never installs a version that is not newer.
- The installer is checked again right before it starts. It is locked from then on, so no other program can swap it in between.
- Addresses are put together from the version number. Nothing GitHub answers can send Oxet to another place.
- An answer that is too large is cut off, and connections must be secure.

**What this does not protect against:** the private key is a secret of the GitHub repository, so that releases are signed there without an extra step. Someone who takes over the GitHub account could sign an update. A program that already runs as the same user can do harm without Oxet.

If the key is lost or replaced, installed versions refuse all later updates, and people have to download one version by hand.

## Rejected

- **The key on a PC of the maintainer:** protects against a stolen GitHub account, but needs a step by hand for each release.
- **Only the checksum on GitHub:** whoever can replace the installer can replace the checksum too.
- **Installing when Oxet closes or opens:** the administrator question would come as a surprise, or when someone needs a task manager quickly.
- **A service that installs without asking:** a program with full rights that listens for new software is a much larger risk than one question per update.
