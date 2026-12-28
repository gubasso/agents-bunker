# Agents interface contract

The public interface of `SPEC-agents.md`.

## File formats

### `agents/<name>.toml`

- Encoding and syntax: UTF-8 TOML, with the common fields of [the catalog](../SPEC-catalog/interface-contract.md#file-formats)
- Rule: `agents:any-program-can-start-an-agent`

| Field                     | Type             | Required | Meaning                                                                             |
| ------------------------- | ---------------- | -------- | ----------------------------------------------------------------------------------- |
| `command`                 | string           | yes      | The base name of the command that selects the file                                  |
| `extends`                 | string           | no       | The agent file that gives each unset field                                          |
| `args`                    | list of strings  | no       | Arguments that the program puts before those of the caller                          |
| `read_only`               | list of paths    | no       | Paths that the agent reads                                                          |
| `writable`                | list of paths    | no       | Paths that hold the state of the agent, in the form of `jail.writable`              |
| `masked`                  | list of tables   | no       | `{ path, keep }`, as in `jail.masked`                                               |
| `env`                     | table of strings | no       | Variables that only this agent needs                                                |
| `protected_project_files` | list of strings  | no       | Files of a project through which the agent starts commands                          |
| `skills`                  | path             | no       | The folder where the agent finds the skills of the user                             |
| `login.files`             | list of paths    | no       | The login files of the agent                                                        |
| `login.visible_reason`    | string           | no       | Why the login files must be in the jail. Without it, the jail hides them            |
| `login.token_env`         | string           | no       | The variable in which the caller passes the login token                             |
| `login.pipe_env`          | string           | no       | The variable that tells the agent the number of the pipe. Required with `token_env` |

## Facts about Claude Code

These facts serve `agents:token-variable-is-handed-over`. They come from a measurement with Claude Code 2.1.358.

- The variable `CLAUDE_CODE_OAUTH_TOKEN_FILE_DESCRIPTOR` holds the number of an open file descriptor that Claude Code inherits.
- Claude Code reads the login token from that descriptor and sends it as `Authorization: Bearer <token>`.

## Facts about OpenCode

These facts serve `agents:login-is-hidden-where-possible` and `shipped-files:four-agents-are-shipped`. They come from a measurement with OpenCode 2.6.7.

- OpenCode keeps its stored logins and its sessions in one database, `$XDG_DATA_HOME/opencode/opencode.db`, with the files `opencode.db-wal` and `opencode.db-shm` beside it.
- OpenCode copies the logins of an `auth.json` in the same folder into the database. After that, it works without the file.
- OpenCode also takes a key from the variable of a provider, such as `ANTHROPIC_API_KEY`, with no stored login.
- OpenCode starts a server in the background, and that server stays after the command ends.

## Facts about pi

These facts serve `agents:needed-login-is-an-accepted-risk`. They come from a measurement with pi 1.11.0.

- pi keeps its logins in `auth.json` in the folder `~/.pi/agent`, or in the folder that `PI_CODING_AGENT_DIR` names.
- When an OAuth login is expired, pi renews it at the next prompt and writes the new access token and the new refresh token into the same file.
- Where a login is expired and pi cannot write into that folder, pi stops with an error.
