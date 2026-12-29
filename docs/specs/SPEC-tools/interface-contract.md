# Tools interface contract

The public interface of `SPEC-tools.md`.

## Commands and flags

| Command                     | Flag or argument | Value | Default | Rule                                         |
| --------------------------- | ---------------- | ----- | ------- | -------------------------------------------- |
| `agents-bunker setup tools` | none             | none  | none    | `tools:tools-are-proposed-from-the-projects` |

## File formats

### `tools/<name>.toml`

- Encoding and syntax: UTF-8 TOML, with the common fields of [the catalog](../SPEC-catalog/interface-contract.md#file-formats)
- Rule: `tools:listed-tool-opens-in-each-session`

| Field                  | Type             | Required | Meaning                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| ---------------------- | ---------------- | -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `kind`                 | string           | yes      | `tool`, or `large-files` for a tool that `large_files.tool` can name                                                                                                                                                                                                                                                                                                                                                                                         |
| `detect.files`         | list of strings  | no       | Paths relative to a project that show the tool, with `*`                                                                                                                                                                                                                                                                                                                                                                                                     |
| `detect.branches`      | list of strings  | no       | Git branches that show the tool                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `show`                 | list of strings  | no       | What the tool reads, in the form of `jail.show`                                                                                                                                                                                                                                                                                                                                                                                                              |
| `write`                | list of strings  | no       | Caches and state of the tool, in the form of `jail.write`                                                                                                                                                                                                                                                                                                                                                                                                    |
| `env`                  | table of strings | no       | Variables. A value that starts with `~/` or with an environment variable, such as `$XDG_CACHE_HOME/foo`, is a path, as in a list of paths. Where the variable is not set, the same rule holds as for a path in a list. A value that the user sets under `jail.env` or `projects."<folder>".env` stays as written. In a file of the kind `large-files`, `{storage_url}`, `{storage_user}`, and `{storage_password}` stand for the address and the fixed login |
| `git_config`           | table of strings | no       | Git settings of the session                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `session_files`        | list of tables   | no       | `{ path, content }`, a client file that the jail shows, apart from the files of the user. It stays in place when the host replaces its own file. Where its folder is a folder of the host that the session can write, the start stops with exit code 78 and names the path. The names of `env` also stand in `content`                                                                                                                                       |
| `login.files`          | list of paths    | no       | Login files that the tool renews itself                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `login.visible_reason` | string           | no       | Why they must be in the jail. Required with `login.files`                                                                                                                                                                                                                                                                                                                                                                                                    |

## Machine output

### `agents-bunker setup tools --json`

- Stream: stdout
- Format: one JSON object with `proposals[]`
- Rule: `tools:tools-are-proposed-from-the-projects`

| Field                       | Type   | Always present | Meaning                                    |
| --------------------------- | ------ | -------------- | ------------------------------------------ |
| `proposals[].project`       | string | yes            | The folder of the project                  |
| `proposals[].tool`          | string | yes            | The name of the tool file                  |
| `proposals[].evidence`      | string | yes            | The file or the branch that shows the tool |
| `proposals[].configuration` | string | yes            | The lines to add to `config.toml`          |
