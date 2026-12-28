# A private folder hides a file that the host can replace

## Context and Problem Statement

The jail hides files such as a login. A process of the host can create or replace such a file during a session.

## Considered Options

- `a private folder over the whole folder` — chosen.
- `a bind over the one file` — rejected: the bind ends when the host replaces the file with a rename, and the jail then shows the new file.
- `an overlay with a deleted entry` — rejected with no measurement: Linux does not define what a change of the lower folder shows.

## Decision Outcome

Chosen option: `a private folder` — nothing that the host does to an entry reaches it.

A masked folder is a `--tmpfs` over the folder, mounted after the folder that holds it. The program creates a missing one on the host with mode 0700 first. Its kept parts are binds on top. To hide one file in a read-only folder, the private folder gets a bind for each other entry and then `--remount-ro`. Enforced by `jail:masked-folder-keeps-named-parts`, `tokens:secret-file-is-hidden-in-the-jail`, and `agents:agent-uses-no-server-outside`.

Measured on 2026-12-28 with bubblewrap 0.13.1 and Linux 7.3.10, inside a read-only folder and a writable one:

- Masked folders that existed or that the program created stayed empty. The host meanwhile created a file, replaced it with a rename, and opened a socket there.
- In the read-only folder with one bind for each entry, a replaced hidden file stayed absent.
- A client file that covers a file of the host in an open writable folder did not hold. After a rename on the host, the jail showed the file of the host. In a masked folder, the client file stayed in place.

## Consequences

- Good: One means serves login files, secret files, and sockets of a server.
- Bad: With one bind for each entry, the jail shows a new or replaced entry only in the next session.
- Bad: If the host renames the masked folder itself, a new folder with the old name shows its content.

## Status

Accepted.
