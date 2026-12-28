# Personal values interface contract

The public interface of `SPEC-personal-values.md`. The configuration keys are in [the configuration contract](../SPEC-config/interface-contract.md#configuration-keys).

## Commands and flags

| Command                              | Flag or argument | Value    | Default            | Rule                                          |
| ------------------------------------ | ---------------- | -------- | ------------------ | --------------------------------------------- |
| `agents-bunker project secrets-path` | `[folder]`       | a folder | the current folder | `personal-values:path-command-names-the-file` |

## File formats

### `<personal_values.folder>/<name>.env`

- Encoding and syntax: UTF-8, one `NAME=value` on each line, as the tool of the user reads it
- Rule: `personal-values:file-name-comes-from-the-origin`

| Origin                               | Name                       |
| ------------------------------------ | -------------------------- |
| `git@github.com:acme/foo.git`        | `github.com/acme/foo.env`  |
| `ssh://git@GitLab.com:22/a/b/c.git`  | `gitlab.com/a/b/c.env`     |
| none, checkout at `~/Projects/notes` | `local/Projects/notes.env` |
| none, checkout at `/srv/notes`       | `local/root/srv/notes.env` |

## Machine output

### `agents-bunker project secrets-path`

- Stream: stdout
- Format: one line, the absolute path. With `--json`, one object with `path` and `exists`
- Rule: `personal-values:path-command-names-the-file`
