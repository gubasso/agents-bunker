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
