# ADR 0004: A small service for per-process network data

**Status:** Accepted

## Problem

Windows only gives per-process network events to administrators. Oxet had to be restarted as administrator every time it was opened. People want to approve this once and then use a normal toggle.

## Decision

A separate program, `oxet-network-helper.exe`, runs as a Windows service named `OxetNetworkHelper`. It counts the bytes each process sends and receives, and answers Oxet with those totals. Oxet itself stays a normal app.

- **Set up once.** The installer registers the service, because it already runs as administrator. The portable version asks for one approval when the toggle is first turned on.
- **Only while needed.** The service starts on demand. Oxet connects when the toggle is on and the layout shows Network. The service stops 10 seconds after the last connection closes, also when Oxet crashes.
- **The toggle is a saved setting.** Until someone uses it, it is on when Windows already allows it: the service is set up, or Oxet runs as administrator. Otherwise it is off. While it is off, the service is never started.
- **Removed on uninstall,** and from Settings.

## Safety

The service runs as LocalSystem, because the system trace needs it. So it is kept as small as possible:

- It keeps only the privileges it needs (`SeSystemProfilePrivilege`, `SeChangeNotifyPrivilege`).
- It accepts one fixed four-byte request, has no other commands, and never reads a path, a name or a number from a client.
- Its pipe refuses other computers. Signed-in users can ask for totals and start the service. They cannot stop or change it, or create the pipe themselves.
- Its file is always in Program Files. If Oxet runs from another folder, setup copies the helper there first, because a service must never run a file that a normal user can replace.
- Oxet checks that the pipe belongs to the service, gives it no identity to use, limits the size of an answer, and stops waiting after one second.

What it exposes: any signed-in user can see how many bytes each process ID on the PC has moved while the service runs. No addresses, names or contents are recorded.

## Rejected

- **Always running Oxet as administrator** (a scheduled task with highest privileges): programs started from Oxet could get administrator rights, and every bug in the interface would matter more.
- **Performance Log Users group:** does not give access to this trace.
- **The same exe as the service:** loads the whole interface into a second process.
