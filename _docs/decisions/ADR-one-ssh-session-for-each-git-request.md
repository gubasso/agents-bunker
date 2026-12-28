# Each git request over HTTP gets its own SSH session

## Context and Problem Statement

An agent uses a git server that has only SSH. The gateway takes the HTTP protocol of git, which has no lasting session.

## Considered Options

- `one SSH session for each HTTP request` — chosen.
- `one SSH session for a whole fetch` — rejected: the gateway would have to match requests to an open session.

## Decision Outcome

Chosen option: `one SSH session for each HTTP request` — the gateway keeps no state.

The first request returns the list of refs. Each later one starts a new session, drops the list, sends the body, and closes the input. The gateway decodes a `gzip` body first. It passes `Git-Protocol` on with `SetEnv=GIT_PROTOCOL`. Enforced by `services:git-servers-over-ssh-are-served`.

Measured on 2026-12-28 with git 2.56.1, OpenSSH 10.6p2, and gitolite 3.6.15, on plain repositories and on gitolite:

- A clone, a shallow clone, a fetch after 70 commits on each side, and a push passed with protocol versions 0, 1, and 2.
- A push has no version 2. With version 2 in the client, it ran with version 0. With version 1, it ran with version 1.
- With no `AcceptEnv GIT_PROTOCOL` on the server, each version fell back to 0 and passed.

A ref moved between the first two requests of a fetch, once forward and once by force:

| Version in use | Result                                                                |
| -------------- | --------------------------------------------------------------------- |
| 0 and 1        | The fetch failed with `upload-pack: not our ref`                      |
| 2              | The fetch passed                                                      |

## Consequences

- Good: The same code serves a plain server and gitolite.
- Bad: On a server with no `AcceptEnv`, a fetch during a push of another user can fail. A second try passes.

## Status

Accepted.
