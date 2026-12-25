# Network helper

**Date:** 2026-12-25. **Build:** release, Windows 11 24H2, x64. **Method:** 1s refresh, Full layout, 12 samples over 36 seconds, not elevated.

| Process | Private RAM | Full RAM | CPU |
|---|---|---|---|
| `oxet-network-helper` | 2.4 MB | 10.7 MB | under 0.1% of one core |

It uses nothing while the switch is off, because it does not run.

## Checked

- **Accuracy:** a 40,000,000 byte download was counted as 40,061,244 bytes (0.15% more, the TLS and HTTP overhead).
- **One approval:** after setup, closing and opening Oxet started the helper without a prompt.
- **Stopping:** it stopped within 10 seconds after Oxet closed, after Oxet was ended as in a crash, and after the switch was turned off with Oxet still open.
- **Rights:** a normal user could not stop, change or remove the service, or create a pipe with its name. A request it does not know closes the connection.
- **Removal:** **Remove helper** deleted the service and its folder.

Not checked yet: the installer's own setup and removal of the helper.
