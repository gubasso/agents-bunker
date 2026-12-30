# Claude Code sessions share one browser login

## Context and Problem Statement

A session of Claude Code needs a login, and the login of the host stays outside the jail. Claude Code renews its login while it runs, so copies of one login end each other.

## Considered Options

- `one shared login folder with a browser login` — chosen.
- `a token from a secret source` — kept as the second way: it needs a setup step and has no Remote Control.
- `share the whole folder of Claude Code` — rejected: a session can leave a hook that another session runs.
- `share only the login file` — rejected: 0 of 32 requests passed.
- `one copy for each session` — rejected: 0 of 32 requests passed.

## Decision Outcome

Chosen option: `one shared login folder with a browser login` — the user logs in once and sets nothing.

The agent file names the folder, so no code knows the variable. A session with a token has an empty, read-only folder in its place, because the shared folder can also hold secrets of plugins. A stopped session gets 30 seconds, because a kill during a renewal loses the login for all sessions.

The sandbox of Claude Code is an offered step: with it, a command cannot reach a server that an earlier command started, and `glab` fails.

Enforced by `agents:login-is-hidden-where-possible` and `jail:stop-signal-reaches-the-command`.

## Consequences

- Good: in a trial, eight jailed sessions renewed at once, and 32 of 32 requests passed.
- Good: with the sandbox, no command in the trials read or changed the login.
- Bad: without it, or with a second `--settings`, each command can read and change the login. Hooks possibly can too.
- Bad: the variable is not documented. If it stops working, each session asks for a login.
- Bad: the trials used made-up logins. They do not show the life of a real login, a company login, or days of use. A check with a real login comes before the first release.

## Status

Accepted.
