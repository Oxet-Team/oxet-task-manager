# Security Policy

Oxet Task Manager is pre-release software and has not yet received an independent security review.

## Reporting a vulnerability

Report suspected vulnerabilities privately through GitHub Security Advisories for this repository. Do not open a public issue for a security report.

Include the Windows version, app version, reproduction steps, and any logs or crash details you can share safely.

## Scope notes

- The normal app runs without elevation; elevation is requested only for optional administrator actions such as per-process network data, Task Manager replacement, service control, and elevated task launches.
- No telemetry is collected or sent. The only thing Oxet uses the internet for is looking for updates on GitHub, which can be turned off.
- Updates are only installed with a correct signature from Oxet's own update key. See [ADR 0007](docs/adr/0007-updates.md).
- Official releases are published on GitHub Releases with SHA-256 checksums. Release builds are currently unsigned; verify `SHA256SUMS.txt` and expect Windows SmartScreen warnings. Download releases only from the official repository.
