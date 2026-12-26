# Network helper

**Date:** 2026-12-25. **Build:** release, Windows 11 24H2, x64. **Method:** 1s refresh, Full layout, 12 samples over 36 seconds, not elevated.

| Process | Private RAM | Full RAM | CPU |
|---|---|---|---|
| `oxet-network-helper` | 2.4 MB | 10.7 MB | under 0.1% of one core |

It uses nothing while the switch is off, because it does not run.

## Checked

- **Accuracy:** a 40,000,000 byte download was counted as 40,061,244 bytes (0.15% more, the TLS and HTTP overhead).
- **Steady speeds (2026-12-26):** a program sent data at a fixed speed to this PC's own address, and each one-second reading was compared with what it had sent. 100% is exact. At 20 KB/s one reading can be off by one packet, which is 5%.

  | Speed | Before | Now |
  |---|---|---|
  | 20 KB/s | 28% to 162% | 95% to 105% |
  | 2 MB/s | 90% to 101% | 100% |
  | As fast as possible | not measured | 99% to 101%, no events lost |

  Before, readings used whatever Windows had handed over by itself, about once a second, from a buffer per processor. Now they ask for the events first, and all processors share the buffers. An answer takes about 31 ms, nearly all of it waiting.
- **One approval:** after setup, closing and opening Oxet started the helper without a prompt.
- **Stopping:** it stopped within 10 seconds after Oxet closed, after Oxet was ended as in a crash, and after the switch was turned off with Oxet still open.
- **Rights:** a normal user could not stop, change or remove the service, or create a pipe with its name. A request it does not know closes the connection.
- **Removal:** **Remove helper** deleted the service and its folder.

Not checked yet: the installer's own setup and removal of the helper.
