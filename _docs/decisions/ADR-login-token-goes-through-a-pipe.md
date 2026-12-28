# The login token of Claude Code goes through a pipe

## Context and Problem Statement

A login token in a variable reaches each command that the agent starts. The program hands it over in another way.

## Considered Options

- `an inherited pipe` — chosen.
- `the variable CLAUDE_CODE_OAUTH_TOKEN` — rejected: the environment of the agent then holds the token.

## Decision Outcome

Chosen option: `an inherited pipe` — Claude Code reads it once, and no environment holds the token.

The program writes the token into a pipe, and `bwrap` passes the open file on. `CLAUDE_CODE_OAUTH_TOKEN_FILE_DESCRIPTOR` names its number. Enforced by `agents:token-variable-is-handed-over`.

Measured on 2026-12-28 with Claude Code 2.1.358, bubblewrap 0.13.1, and Linux 7.3.10, with a planted token and a fake API that logs each request:

- Each request carried `Authorization: Bearer` with the planted token.
- A command that the agent ran found the token in no environment. The pipe was not open in the command, and no open file with that number was readable in another process.
- No file of the state folder held the token.
- A jail with the process table of the host could not read the environment of the program that started it, or of another process of the user. The answer was "Permission denied", because the jail has its own user namespace.

## Consequences

- Good: The program needs no other guard for its own environment.
- Bad: The means depends on a variable that the public documentation of Claude Code does not describe.

## Status

Accepted.
