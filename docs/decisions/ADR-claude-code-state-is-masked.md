# The state folder of Claude Code is masked

## Context and Problem Statement

Claude Code keeps its login file directly in its state folder, `~/.claude` or `$CLAUDE_CONFIG_DIR`. The jail must hide the login and keep the state.

## Considered Options

- `a masked folder with kept parts` — chosen.
- `the whole folder writable` — rejected: the jail read a login that the host created later.
- `a separate state folder with links to the files of the user` — rejected: the program must keep the links.
- `.claude.json and settings.json writable` — rejected: a command in the jail added an MCP server and a hook, and the host ran both.
- `.claude.json read-only` — rejected: Claude Code stores the keys of MCP servers there as plain text.

## Decision Outcome

Chosen option: `a masked folder` — it hides the login for each caller.

- Kept: `projects`, `plans`, and `tasks` as folders, and `history.jsonl` as a writable file.
- Read-only: `settings.json`, `CLAUDE.md`, `skills`, `agents`, `commands`, `rules`, `plugins`, and `output-styles`.
- Private: `.claude.json`, a file from `--file`, because Claude Code replaces it with a rename.
- Left out: `file-history`, which can hold copies of hidden files.

Enforced by `agents:login-is-hidden-where-possible` and `jail:masked-folder-keeps-named-parts`.

Measured on 2026-12-28 with Claude Code 2.1.358 and bubblewrap 0.13.1, against a fake API with planted logins, with and without `CLAUDE_CONFIG_DIR`:

- The login stayed hidden when the host created or replaced it.
- A second session continued the first one with `--continue`.
- `{"hasCompletedOnboarding":true}` in `.claude.json` leaves one question, the trust of the folder. An entry with `hasTrustDialogAccepted` for the main checkout under `projects` removes it.

## Consequences

- Good: A command in the jail cannot add the hook or the MCP server that ran on the host.
- Bad: `projects` stays writable, and the host reads it. A session reads the conversations of all projects.
- Bad: A session reads a token under `env` in `settings.json`.
- Bad: A session has no theme and no MCP server of the user, and keeps no new setting.
- Bad: A replaced `settings.json` shows in the next session.

## Status

Accepted.
