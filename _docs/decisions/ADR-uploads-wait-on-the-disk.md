# An upload waits on the disk until it is whole

## Context and Problem Statement

rclone stores what it receives. A client or a service can stop in the middle of an upload.

## Considered Options

- `write the upload to the disk, then send it` — chosen.
- `forward the upload as a stream` — rejected: after a break at 10 of 40 MiB, the storage showed a file of 10 MiB as complete.

## Decision Outcome

Chosen option: `write the upload to the disk, then send it` — rclone then never sees a part.

`rclone serve webdav` listens with `--addr unix://` in a folder with mode 0700 and with `--vfs-cache-mode off`. The gateway opens a file, deletes its name at once, and writes the upload into it. The system frees the space when the gateway closes the file or ends. Enforced by `storage:write-is-stored-before-the-answer`.

Measured on 2026-12-28 with rclone 1.76.1 as server and client, git-annex 10.20260901, DVC 3.67.1, and an encrypted remote:

- Each client stored, read, and deleted a file of 200 MiB. git-annex and rclone also moved it. git-annex passed with chunks of 20 MiB too.
- When the answer 201 arrived, the storage held all 200 MiB.
- After a client stopped in the middle, the file did not exist.
- When the service stopped in the middle, the answer was 405.
- No file was left on the disk of the host.
- rclone used up to 120 MiB of memory.

## Consequences

- Good: A crash of the gateway leaves no copy of an upload.
- Bad: An upload needs free space of its own size on the host, and the service receives it only after the client sent it.

## Status

Accepted.
