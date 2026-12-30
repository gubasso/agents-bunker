# The network stays open and signals stay in the session

## Context and Problem Statement

A session needs the network and starts programs. A secret can leave through the network, and a session can end programs of the user. Each limit also breaks a part of the daily work.

## Considered Options

- `an open network, and signals only inside the session by default` — chosen.
- `a list of allowed servers` — rejected: it needs a proxy and a private network for each session, and an allowed server can still receive a secret.
- `signals to each program of the user by default` — rejected: one command can then end other programs, and unsaved work is lost.
- `a prompt that asks the user to allow a refused request` — rejected: a refusal names its reason and its setting.
- `limits on memory and processor time` — rejected: the user can set them from outside the jail.
- `a part that ends the programs that a session leaves behind` — rejected: such a program can be wanted, and the user can end it on the host.

## Decision Outcome

Chosen option: `an open network, and signals only inside the session by default` — the user decides what a session sees and ends.

The mode `see` is the default, because a session sees the programs of the user, but sends them no signal. With `manage`, it can end them.

Enforced by `jail:network-and-processes-are-shared`, `jail:failed-start-runs-nothing`, and `gateway:refusal-names-its-reason`.

## Consequences

- Good: local servers and package registries work with no setting.
- Good: by default, a command such as `pkill` ends no other program of the user.
- Bad: a session can send each file that it can read to any server.
- Bad: a session sees the start commands of all programs, and its background programs can go on after it.
- Bad: with `see`, a session can still end a program of the user through the limit of processor time.
- Bad: with a kernel before Linux 6.12 or with Landlock off, no session starts until the user sets `manage`.

## Status

Accepted
