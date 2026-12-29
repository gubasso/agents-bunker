# Agents interface contract

The public interface of `SPEC-agents.md`.

## File formats

### `agents/<name>.toml`

- Encoding and syntax: UTF-8 TOML, with the common fields of [the catalog](../SPEC-catalog/interface-contract.md#file-formats)
- Rule: `agents:any-program-can-start-an-agent`

| Field                     | Type             | Required | Meaning                                                                                                                                                                                                                                                                                                                                                                                            |
| ------------------------- | ---------------- | -------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `command`                 | string           | yes      | The base name of the command that selects the file                                                                                                                                                                                                                                                                                                                                                 |
| `extends`                 | string           | no       | The agent file that gives each unset field                                                                                                                                                                                                                                                                                                                                                         |
| `args`                    | list of strings  | no       | Arguments that the program puts before those of the caller. An entry that holds `{login_file}` is repeated for each file of `login.files`                                                                                                                                                                                                                                                          |
| `read_only`               | list of paths    | no       | Paths that the agent reads                                                                                                                                                                                                                                                                                                                                                                         |
| `writable`                | list of paths    | no       | Paths that hold the state of the agent, in the form of `jail.writable`                                                                                                                                                                                                                                                                                                                             |
| `masked`                  | list of tables   | no       | `{ path, keep }`, as in `jail.masked`                                                                                                                                                                                                                                                                                                                                                              |
| `env`                     | table of strings | no       | Variables that only this agent needs                                                                                                                                                                                                                                                                                                                                                               |
| `protected_project_files` | list of strings  | no       | Files and folders of a project through which the agent starts commands, relative to a main checkout                                                                                                                                                                                                                                                                                                |
| `skills`                  | path             | no       | The folder where the agent finds the skills of the user                                                                                                                                                                                                                                                                                                                                            |
| `session_files`           | list of tables   | no       | `{ path, content }`, a client file that the jail shows, apart from the files of the user. It stays in place when the host replaces its own file. Where its folder is a folder of the host that the session can write, the start stops with exit code 78 and names the path. In `content`, `{main_checkout}` stands for the root of the main checkout, or for the start folder outside a repository |
| `session.folders`         | table of strings | no       | A variable and the name of its folder, such as `CODEX_HOME = "home"`, or a path in place of the variable, such as `"$XDG_DATA_HOME/opencode" = "data"`. The folder is `$XDG_DATA_HOME/agents-bunker/clients/<agent>/<name>`, where `<agent>` is the name of the file that sets the field. By `agents:sessions-have-a-folder-of-their-own`                                                          |
| `safeguard.file`          | path             | no       | The file for the entry of the git safeguard on the host                                                                                                                                                                                                                                                                                                                                            |
| `safeguard.session_file`  | path             | no       | The same file in the folder of the sessions, such as `$CODEX_HOME/hooks.json`. Required with `file` where the agent file names a variable under `session.folders`                                                                                                                                                                                                                                  |
| `safeguard.entry`         | string           | no       | The exact entry. Required with `file`                                                                                                                                                                                                                                                                                                                                                              |
| `safeguard.steps`         | list of strings  | no       | What the user does after it, such as to trust a new hook                                                                                                                                                                                                                                                                                                                                           |
| `login.files`             | list of paths    | no       | The login files of the agent                                                                                                                                                                                                                                                                                                                                                                       |
| `login.visible_reason`    | string           | no       | Why the login files must be in the jail. Without it, the jail hides them                                                                                                                                                                                                                                                                                                                           |
| `login.token_env`         | string           | no       | The variable in which the caller passes the login token                                                                                                                                                                                                                                                                                                                                            |
| `login.pipe_env`          | string           | no       | The variable that tells the agent the number of the pipe. Required with `token_env`                                                                                                                                                                                                                                                                                                                |

## Facts about Claude Code

These facts serve `agents:token-variable-is-handed-over`. They come from a measurement with Claude Code 2.1.358.

- The variable `CLAUDE_CODE_OAUTH_TOKEN_FILE_DESCRIPTOR` holds the number of an open file descriptor that Claude Code inherits.
- Claude Code reads the login token from that descriptor and sends it as `Authorization: Bearer <token>`.

These facts serve `agents:login-is-hidden-where-possible` and `jail:masked-folder-keeps-named-parts`. They come from a measurement with the same version.

- The state folder is `~/.claude`, or the folder that `CLAUDE_CONFIG_DIR` names. The login file stands directly in it, beside files that a session writes.
- `.claude.json` stands in the home folder, or in the folder that `CLAUDE_CONFIG_DIR` names. It holds the keys of MCP servers as plain text. Claude Code replaces the file with a rename.
- A hook in `settings.json` and an MCP server in `.claude.json` start commands in the next session, also on the host.
- With `hasCompletedOnboarding` in `.claude.json`, Claude Code asks only whether the user trusts the folder. An entry for the root of the main checkout under `projects`, with `hasTrustDialogAccepted`, answers that question.
- The folder `file-history` holds copies of the files that a session changed.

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

## Facts about pi

These facts serve `agents:needed-login-is-an-accepted-risk`. They come from a measurement with pi 1.11.0.

- pi keeps its logins in `auth.json` in the folder `~/.pi/agent`, or in the folder that `PI_CODING_AGENT_DIR` names.
- When an OAuth login is expired, pi renews it at the next prompt and writes the new access token and the new refresh token into the same file.
- Where a login is expired and pi cannot write into that folder, pi stops with an error.
- The help of pi names no shared server.

## Facts about the folders of Codex and pi

These facts serve `agents:sessions-have-a-folder-of-their-own` and `agents:session-changes-no-code-of-its-agent`. They come from measurements with Codex 0.167.0 and pi 1.11.0, and from the public documentation of both.

- `CODEX_HOME` names the folder of Codex. It holds the settings, the hooks, the rules, the login, the conversations, the databases, and the package of a standalone Codex. The folder must exist when the variable is set.
- `codex login` writes a new file and puts it in the place of `auth.json`, so it needs a writable folder.
- `PI_CODING_AGENT_DIR` names the folder of pi. It holds the settings, the extensions, the packages of npm, the login, the conversations, and `trust.json` with the projects that the user trusts. The option `--agent-dir` of pi wins over the variable. The jail still shows only the opened folders.
- pi writes its login into the same file, and creates the folder `auth.json.lock` beside it for that time. A key in `auth.json` can be a command, which pi runs.
- pi keeps translated extensions in `~/.cache/pi/`, which is private in a session.

## Facts about shared servers of Codex and Claude Code

These facts serve `agents:agent-uses-no-server-outside`. They come from a measurement with Codex 0.167.0 and Claude Code 2.1.358.

- Codex connects to a shared server where one listens on `$CODEX_HOME/app-server-control/app-server-control.sock`. Where the socket does not exist, Codex runs without it. With `--no-daemon`, Codex does not connect.
- Claude Code has one supervisor for each configuration folder. Its socket is `/tmp/cc-daemon-<user id>/<id>/control.sock`. `claude --bg` asks the supervisor to start the session, so the session runs where the supervisor runs.
- With a private `/tmp`, `claude --bg` in the jail does not reach a supervisor on the host. `CLAUDE_CODE_TMPDIR` and `XDG_RUNTIME_DIR` do not move the socket.
