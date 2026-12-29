# A NixOS test gives a real user manager

## Context and Problem Statement

The gateway runs under the systemd user manager. A test of it needs a user manager that belongs to no real user of the host.

## Considered Options

- `a NixOS test in a virtual machine` — chosen.
- `the user manager of the host` — rejected: a test then changes the services of the user.

## Decision Outcome

Chosen option: `a NixOS test` — nixpkgs has the test driver, and the machine starts empty each time.

The test is `pkgs.testers.runNixOSTest` with one normal user. `linger = true` starts the user manager with no login. The test waits with `wait_for_unit("default.target", "<user>")` and runs commands with `su - <user>` and `XDG_RUNTIME_DIR=/run/user/<uid>`. It serves the tests of `program:linux-with-systemd-only`.

Measured on 2026-12-28 with nixpkgs `08188e72276848880a783b2a36619fe3766f3173`, systemd 262.2, and Linux 6.18.71, with 1024 MiB of memory:

- The user manager reported `running`.
- `systemd-run --user --wait --pipe` ran a command as the user.
- `bwrap` started a command for the user.
- The whole test took 20 seconds after the build.

## Consequences

- Good: No test touches the user manager of a real user.
- Bad: The test needs `/dev/kvm`, so an agent session with no access to it cannot run the test.

## Status

Accepted.
