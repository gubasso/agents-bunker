# Agents interface contract

The public interface of `SPEC-agents.md`.

## File formats

### `agents/<name>.toml`

- Encoding and syntax: UTF-8 TOML, with the common fields of [the catalog](../SPEC-catalog/interface-contract.md#file-formats)
- Rule: `agents:any-program-can-start-an-agent`

A required field of this table can come from the file that `extends` names. It is missing only where neither file sets it. For `session.folders`, `session_files`, and `hidden_folders`, an agent file under `agents` counts as in use.

| Field                     | Type             | Required | Meaning                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| ------------------------- | ---------------- | -------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `command`                 | string           | yes      | The base name of the command that selects the file                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `extends`                 | string           | no       | The agent file that gives each unset field. A file of the user with the name of a shipped file can name itself here, and the shipped file then gives them                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `args`                    | list of strings  | no       | Arguments that the program puts before those of the caller. `{$NAME}` in an entry stands for a folder of the sessions, as the text below this table says                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `show`                    | list of strings  | no       | What the agent reads, in the form of `jail.show`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `write`                   | list of strings  | no       | What holds the state of the agent, in the form of `jail.write`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `env`                     | table of strings | no       | Variables that only this agent needs                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `protected_project_files` | list of strings  | no       | Files and folders of a project through which the agent starts commands, relative to a main checkout                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `hidden_folders`          | list of paths    | no       | Folders of the host that lead to a server of the agent or hold its login, such as `$XDG_STATE_HOME/opencode`. The jail hides them in each session, whichever agent runs, by `agents:agent-uses-no-server-outside`. A user who names the folder of a server in one of them, or a file in it, opens the server of the host to a session of that agent, and that server runs tools outside the jail                                                                                                                                                                             |
| `skills`                  | path             | no       | The folder where the agent finds the skills of the user                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `session_files`           | list of tables   | no       | `{ path, content }`, a client file that the jail shows, apart from the files of the user. It stays in place when the host replaces its own file. Where its folder is a folder of the host that the session can write, also where a link leads there, the start stops with exit code 78, because the text of the program can otherwise replace a file of the user. The message names the client file, the link where there is one, and the real place. In `content`, `{main_checkout}` stands for the root of the main checkout, or for the start folder outside a repository |
| `session.folders`         | table of strings | no       | A variable and the name of its folder, such as `CODEX_HOME = "data"`, or a path in place of the variable, such as `"$XDG_DATA_HOME/opencode" = "data"`. The folder is `$XDG_DATA_HOME/agents-bunker/clients/<agent>/<name>`, where `<agent>` is the name of the file that sets the field. By `agents:sessions-have-a-folder-of-their-own`                                                                                                                                                                                                                                    |
| `login.files`             | list of paths    | no       | The login files of the agent                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `login.visible_reason`    | string           | no       | Why the login files must be in the jail. Without it, or where the agent file is neither in use nor listed under `agents`, the jail hides them. A token hides them too, by `agents:token-variable-is-handed-over`. Where the path of one of these files is in a folder of `session.folders`, also of a missing file, the reason covers only such files, and the jail hides each other one                                                                                                                                                                                     |
| `login.token_env`         | string           | no       | The variable in which the caller passes the login token                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `login.pipe_env`          | string           | no       | The variable that tells the agent the number of the pipe. Required with `token_env`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `login.token_step`        | string           | no       | What the user does to get a login token, such as `claude setup-token`. Messages show it, by `tokens:agent-login-has-a-source`                                                                                                                                                                                                                                                                                                                                                                                                                                                |

`{$NAME}` in an entry of `args`, such as `{$CODEX_HOME}`, names the folder that the session uses for that variable of `session.folders`. It stands for the real path that the folder has in the jail, as an absolute path with each link resolved there. The author of the agent file writes the quotes that the agent needs around it. Where this real path holds a quote, which is `"` or `'`, a `\`, a control character, or one of `*`, `?`, `[`, `]`, `{`, and `}`, or is not valid UTF-8, the start stops with exit code 78. The message names the path and a way out, such as another `XDG_DATA_HOME`. Otherwise the agent can read another path, a pattern, or no setting at all. It also stops with 78 where `{$` has a name that `session.folders` does not hold, or no `}`. The user documentation says beside `args` that an argument with this folder does not cover a login file in another folder.

## Facts about Claude Code

These facts serve `agents:token-variable-is-handed-over`. They come from a measurement with Claude Code 2.1.358.

- The variable `CLAUDE_CODE_OAUTH_TOKEN_FILE_DESCRIPTOR` holds the number of an open file descriptor that Claude Code inherits.
- Claude Code reads the login token from that descriptor and sends it as `Authorization: Bearer <token>`.
- With a token and an empty, read-only login folder, Claude Code starts, answers, asks nothing, and sends only the token, with `-p` and in a terminal. This holds with and without a login file in the folder on the host, and no file there changes. With no token, it sends the login. The values were made up.
- In that empty folder, it only tries to read the login file and `plugins/pending-set-aside`.
- Not tried: a long session, a renewal of the token, `/login` in a session with a token, and a plugin that keeps options in that folder.

These facts serve `agents:login-is-hidden-where-possible` and `shipped-files:four-agents-are-shipped`. They come from a measurement with the same version.

- The state folder is `~/.claude`, or the folder that `CLAUDE_CONFIG_DIR` names. The login file stands directly in it, beside files that a session writes.
- `.claude.json` stands in the home folder, or in the folder that `CLAUDE_CONFIG_DIR` names. It holds the keys of MCP servers as plain text. Claude Code replaces the file with a rename. A session does not see the file of the host. A change is gone after the session, the file of the host stays as it is, and where none is there, none appears. Two starts, one after the other, ask no question of the first setup.
- Where `sessions` in the folder of `CLAUDE_CONFIG_DIR` is a link to a folder outside, and an own agent file names it under `write`, the session sees the link and writes at its real place, with and without a token. With a line under `show` alone, it sees the link and nothing behind it.
- A hook in `settings.json` and an MCP server in `.claude.json` start commands in the next session, also on the host.
- With `hasCompletedOnboarding` in `.claude.json`, Claude Code asks only whether the user trusts the folder. An entry for the root of the main checkout under `projects`, with `hasTrustDialogAccepted`, answers that question.
- After a yes to the question about the key in `ANTHROPIC_API_KEY`, Claude Code writes `"customApiKeyResponses": { "approved": ["<last 20 characters of the key>"], "rejected": [] }` into `.claude.json`. After a no, the text stands under `rejected`. The whole key is never there.
- With this approval and the two answers above, Claude Code asks nothing at the start. Another key brings the question back, and a key with the same last 20 characters does not. The trial used a made-up key, `~/.claude.json`, and a start of `claude` itself. Not tried: the approval in the folder that `CLAUDE_CONFIG_DIR` names.
- The folder `file-history` holds copies of the files that a session changed.

These facts serve `agents:needed-login-is-an-accepted-risk` and `jail:stop-signal-reaches-the-command`. They come from a trial with the same version, made-up logins, and a server that accepts each renewal once. The trial did not run agents-bunker.

- The variable `CLAUDE_SECURESTORAGE_CONFIG_DIR` names the folder of the login. The public documentation does not name it.
- Eight sessions in jails of their own shared only this folder and renewed the login at the same time. Each of 32 requests passed. Where the jails shared only the file, none of 32 passed, and the login was lost.
- A session that starts during a renewal waits for its end. The trial held a renewal for 8 seconds.
- After SIGKILL during a renewal, each start failed for about 50 seconds. Then Claude Code asked for a login.
- After the end of a login, one new login was enough for three open sessions, with no restart.
- Not measured: how long a real login lasts and a real renewal takes, a second use of one renewal at the real server, a login of a company, and a sleep of the computer.

These facts serve `skills:setup-skill-checks-the-agents`. They come from trials with Claude Code 2.1.358, bubblewrap 0.13.1, and Linux 7.3.10, with the sandbox of Claude Code on.

- A server that one command starts cannot be reached by the next command. Both work in one command.
- A command under `sandbox.excludedCommands`, and each program that it starts, can read the login.
- Claude Code uses only the last `--settings`, as a whole. The settings in `~/.claude/settings.json` join with it, and `--settings` wins.
- `glab` does not reach the gateway from a sandboxed command, because a Go program uses no proxy for a loopback address.

These facts serve the same rule. They come from the public documentation of Claude Code.

- For `sandbox.network.allowedDomains`, it names an exact host and a form such as `*.example.com`, and not the value `*`.
- Hooks, local MCP servers, each other program that the settings or a plugin of Claude Code name, such as the status line, and a command that the user types after `!` run outside the sandbox.

## Facts about OpenCode

These facts serve `agents:login-is-hidden-where-possible`, `agents:agent-uses-no-server-outside`, and `shipped-files:four-agents-are-shipped`. They come from a measurement with OpenCode 2.6.7.

- OpenCode keeps its stored logins and its sessions in one database, `$XDG_DATA_HOME/opencode/opencode.db`, with the files `opencode.db-wal` and `opencode.db-shm` beside it.
- OpenCode copies the logins of an `auth.json` in the same folder into the database. After that, it works without the file.
- OpenCode also takes a key from the variable of a provider, such as `ANTHROPIC_API_KEY`, with no stored login.
- OpenCode starts one server for each user in the background, and that server stays after the command ends. Each later `opencode` of the user connects to it, and the server runs the tools.
- `$XDG_STATE_HOME/opencode/service.json` holds the address and the password of that server. `$XDG_CONFIG_HOME/opencode/service.json` holds the same password.
- With `--standalone`, `opencode` starts a private server in place of the shared one. The option works before and after a subcommand.
- With the key `disabled` set to `true` in the second file, each `opencode` starts a private server, also while a shared server runs on the host.
- Where `opencode` cannot see the first file, it starts its own server on the fixed port 49374, and stops with an error when that port is in use. The key `port` in the second file sets another port.
- In a session, `opencode service start` starts the shared server on that port, also with `disabled`. Its address and password are in the private state folder, so no other session finds it. `opencode service stop` in the same session ends it.
- The end of the session does not end that server, and no later `opencode service stop` finds it. An OpenCode on the host without `disabled` then starts no server of its own. `opencode service start` exits with 1, names the port and the process, and proposes `opencode service set port <port>`. The terminal interface showed `Starting background server...` for the 20 seconds of the measurement.

## Facts about pi

These facts serve `agents:needed-login-is-an-accepted-risk`. They come from a measurement with pi 1.11.0.

- pi keeps its logins in `auth.json` in the folder `~/.pi/agent`, or in the folder that `PI_CODING_AGENT_DIR` names.
- When an OAuth login is expired, pi renews it at the next prompt and writes the new access token and the new refresh token into the same file.
- Where a login is expired and pi cannot write into that folder, pi stops with an error.
- The help of pi names no shared server.

## Facts about the folders of Codex and pi

These facts serve `agents:sessions-have-a-folder-of-their-own`, `agents:session-changes-no-code-of-its-agent`, and `shipped-files:codex-commands-cannot-read-the-login`. They come from measurements with Codex 0.167.0 and pi 1.11.0, and from the public documentation of both.

- `CODEX_HOME` names the folder of Codex. It holds the settings, the hooks, the rules, the login, the conversations, the databases, and the package of a standalone Codex. The folder must exist when the variable is set.
- Codex keeps the logins of MCP servers in `.credentials.json` in its folder, and pi keeps them in `mcp-auth.json` in its folder. Each file is missing until such a login exists.
- Codex has a public setting that refuses a file or a folder to its commands. Two arguments with this setting do not add up: the later one replaces the earlier one. With the setting, a command of Codex sees only its own processes, and it reaches the network.
- With the setting on a file, a command that already runs can read a file that comes to that place by a rename. With the setting on the folder, no command can.
- Where the setting names the folder through a link, Codex does not start. With the real path that the folder has in the jail, it starts, and the login stays closed through the link too.
- Codex reads the value of `--config` as TOML, and as plain text where it is no valid TOML. A path in that setting can be a pattern, such as one with `*`.
- Codex copies the state of the shell one time for each conversation, in a shell outside its sandbox that runs the startup files of the home folder. With the public option `features.shell_snapshot=false`, it makes no copy.
- With the setting on its folder, Codex still lists the skills in `skills` and in `plugins` there, and no command can read their files or run their scripts. The skills in `~/.agents/skills` work.
- With the right to write `plugins` in that folder, a command can place an MCP server there. Codex starts it outside its sandbox the next time, and it can read the login.
- In a project, Codex starts an MCP server from `.codex/config.toml` in the folder of the start, outside its sandbox, and the server can read the login. `codex exec` asks nothing, and the terminal asks one time for the folder. Rules in `.codex/rules` do not open the login.
- `codex login` writes a new file and puts it in the place of `auth.json`, so it needs a writable folder.
- `PI_CODING_AGENT_DIR` names the folder of pi. It holds the settings, the extensions, the packages of npm, the login, the conversations, and `trust.json` with the projects that the user trusts. The option `--agent-dir` of pi wins over the variable. The jail still shows only the opened folders.
- pi writes its login into the same file, and creates the folder `auth.json.lock` beside it for that time. A key in `auth.json` can be a command, which pi runs.
- pi keeps translated extensions in `~/.cache/pi/`, which is private in a session.

## Facts about shared servers of Codex and Claude Code

These facts serve `agents:agent-uses-no-server-outside`. They come from a measurement with Codex 0.167.0 and Claude Code 2.1.358.

- Codex connects to a shared server where one listens on `$CODEX_HOME/app-server-control/app-server-control.sock`. Where the socket does not exist, Codex runs without it. With `--no-daemon`, Codex does not connect.
- Claude Code has one supervisor for each configuration folder. Its socket is `/tmp/cc-daemon-<user id>/<id>/control.sock`. `claude --bg` asks the supervisor to start the session, so the session runs where the supervisor runs.
- With a private `/tmp`, `claude --bg` in the jail does not reach a supervisor on the host. `CLAUDE_CODE_TMPDIR` and `XDG_RUNTIME_DIR` do not move the socket.
