# Setup interface contract

The public interface of `SPEC-setup.md`.

## Commands and flags

| Command                | Flag or argument | Value | Default | Rule                                         |
| ---------------------- | ---------------- | ----- | ------- | -------------------------------------------- |
| `agents-bunker setup`  | `--yes`          | none  | off     | `setup:setup-shows-its-changes-first`        |
| `agents-bunker setup`  | `--check`        | none  | off     | `setup:setup-shows-its-changes-first`        |
| `agents-bunker setup`  | `--print`        | none  | off     | `setup:user-decides-where-the-setup-lands`   |
| `agents-bunker setup`  | `--remove`       | none  | off     | `setup:removal-leaves-the-files-of-the-user` |
| `agents-bunker status` | none             | none  | none    | `setup:status-names-each-listener`           |

The other commands of `setup` are `setup tools`, `setup token`, `setup tool`, and `setup skills`, each in the contract of its domain.

## File formats

### The files that setup creates

- Encoding and syntax: as the reader of each file needs it
- Rule: `setup:setup-makes-a-host-ready`

| Path                                                                   | Holds                                                             |
| ---------------------------------------------------------------------- | ----------------------------------------------------------------- |
| `$XDG_CONFIG_HOME/agents-bunker/config.toml`                           | A first configuration with `version = 1`, only where none exists  |
| `$XDG_CONFIG_HOME/systemd/user/agents-bunker.service`                  | The background service of the gateway                             |
| each missing writable path that `setup:setup-makes-a-host-ready` names | An empty folder, or an empty file for an entry of the kind `file` |
| `$XDG_STATE_HOME/agents-bunker/`                                       | The stored tokens and the certificate authority, mode 0700        |

## Machine output

### `agents-bunker setup --json`

- Stream: stdout
- Format: one JSON object with `changes[]` and `open_steps[]`. Each subcommand of `setup` prints the same object, except `setup tools`, which has its own
- Rule: `setup:setup-shows-its-changes-first`

| Field              | Type    | Always present | Meaning                                 |
| ------------------ | ------- | -------------- | --------------------------------------- |
| `changes[].action` | string  | yes            | `create`, `change`, or `remove`         |
| `changes[].kind`   | string  | yes            | `folder`, `file`, `service`, or `token` |
| `changes[].target` | string  | yes            | The path, or the name of the service    |
| `changes[].done`   | boolean | yes            | `false` with `--check`                  |
| `open_steps[]`     | string  | yes            | Each step that the user must still do   |

### `agents-bunker setup --print --json`

- Stream: stdout
- Format: one JSON object with `files[]`, each with `path`, `mode`, and `content`. `setup tool` and `setup skills` print the same object with `--print`
- Rule: `setup:user-decides-where-the-setup-lands`

### `agents-bunker status --json`

- Stream: stdout
- Format: one JSON object
- Rule: `setup:status-names-each-listener`

| Field              | Type    | Always present | Meaning                        |
| ------------------ | ------- | -------------- | ------------------------------ |
| `scope`            | string  | yes            | `host` or `jail`               |
| `gateways[].name`  | string  | yes            | The service                    |
| `gateways[].port`  | integer | yes            | The local port                 |
| `gateways[].state` | string  | yes            | `listening` or `not listening` |
