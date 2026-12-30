# A look at each line of `config` decides on `commondir`

## Context and Problem Statement

A `commondir` in a git folder names the folder with the hooks and the configuration. The program creates a right one, so that no session can create a wrong one. Beside a `commondir`, git ignores `core.bare` and `core.worktree` of `config`. So the program must know that `config` sets neither of them to another value, also not through an include.

## Considered Options

- `a look at each line for the usual form of git` — chosen.
- `a reader for the whole format of git` — rejected: it repeats rules of git that the program must then follow in each new version.

## Decision Outcome

Chosen option: `a look at each line for the usual form of git` — each other form counts as a reason for no `commondir`, so a doubt has the safe result.

The look removes each white space of a line, also a carriage return, because git skips it before a key. It does not know the section of a key.

This is enough for two reasons. After the first protected start, no session can change `config`. Before that start, a session can write hooks into its own repository, so a missed form opens nothing new there.

Enforced by `write-set:git-hooks-stay-protected`.

Measured on 2026-12-30 with git 2.56.1: git reads `core.worktree`, `core.bare`, and an include also after a carriage return at the start of a line.

## Consequences

- Good: The program needs no reader for the format of git.
- Bad: Some rare forms get no protected `commondir`, for example a `]` in the name of a branch. One line on stderr says so. A plain `bare = true` in another section than `core` gets none either, and no line says so.
- Bad: If a right `commondir` is there and `config` gets such a form later, the next start stops. The message names the line and says to delete `commondir`.

## Status

Accepted.
