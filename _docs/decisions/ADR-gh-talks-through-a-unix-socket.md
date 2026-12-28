# gh talks to the gateway through a Unix socket

## Context and Problem Statement

`gh` must act on the repository of the folder where it runs, and the clone must stay unchanged. `gh` compares hosts with no port, and the gateway has a port.

## Considered Options

- `the key http_unix_socket and the host localhost` — chosen.
- `GH_REPO` — rejected: it names one repository for each folder.
- `the host 127.0.0.1` — rejected: in a clone of GitLab, which has the same local host, `gh` acted on the GitHub repository of the same name.

## Decision Outcome

Chosen option: `the key http_unix_socket and the host localhost` — `gh` then reads the repository from the remote.

`GH_HOST` is `localhost`, and `insteadOf` gives GitHub addresses on `localhost`. `https://localhost/` needs an entry too, for `gh repo clone`. `GH_ENTERPRISE_TOKEN` and `GH_TOKEN` hold dummy values. Enforced by `shipped-files:gh-works-inside-a-clone`, `services:clones-stay-unchanged`, `gateway:service-can-have-a-socket`, `gateway:unknown-host-is-refused`, and `answers:redirect-is-followed-on-the-host`.

Measured on 2026-12-28 with gh 2.108.0 and git 2.56.1 against a fake GitHub:

- `gh pr view 1` printed the title, the state, and the body of the pull request of the clone.
- `gh` used the current clone for `https`, `ssh`, and short SSH remotes.
- Releases, runs, pull requests, GraphQL, and lists of several pages sent each API request to the socket.
- Absolute addresses arrive with the host `api.github.com` or `uploads.github.com` and with no `/api/v3`.
- `gh` also sends a redirect to a storage host through the socket. The gateway follows it itself, only to `https` and with no credential.
- A stream of 4 GiB passed. After a break, `gh` exited with 1.
- `git` cloned, fetched, pushed, and read submodules.

## Consequences

- Good: No answer needs a change, and no request goes past the gateway.
- Bad: The gateway must refuse each unknown host.
- Bad: A broken `gh release download` leaves a partial file.

## Status

Accepted.
