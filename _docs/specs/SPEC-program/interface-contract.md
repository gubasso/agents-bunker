# Program interface contract

The shared interface of every command. Each entry serves the rule of `SPEC-program.md` that its `Rule` column names.

## Commands and flags

| Command                                                                   | Flag or argument | Value | Default                        | Rule                            |
| ------------------------------------------------------------------------- | ---------------- | ----- | ------------------------------ | ------------------------------- |
| `agents-bunker`                                                           | none             | none  | prints the usage, exit code 64 | `program:help-on-every-command` |
| `agents-bunker`                                                           | `--version`      | none  | off                            | `program:help-on-every-command` |
| each command                                                              | `--help`         | none  | off                            | `program:help-on-every-command` |
| each command that reads, `agents-bunker setup`, and each subcommand of it | `--json`         | none  | off                            | `program:json-is-versioned`     |

## Exit codes

| Code | Meaning                                                                                                                            | Rule                           |
| ---- | ---------------------------------------------------------------------------------------------------------------------------------- | ------------------------------ |
| `0`  | The command did what it names                                                                                                      | `program:exit-codes-are-fixed` |
| `1`  | A soft check warned under `--strict`                                                                                               | `program:exit-codes-are-fixed` |
| `64` | The usage is wrong                                                                                                                 | `program:exit-codes-are-fixed` |
| `69` | The system, a service, or the gateway is not available, or the program cannot write its output. A closed pipe changes no exit code | `program:exit-codes-are-fixed` |
| `70` | The jail cannot start                                                                                                              | `program:exit-codes-are-fixed` |
| `77` | The program refuses the command here, or the user declined                                                                         | `program:exit-codes-are-fixed` |
| `78` | The configuration holds an error, or a hard check failed                                                                           | `program:exit-codes-are-fixed` |

## Machine output

### Each command with `--json`

- Stream: stdout
- Format: one JSON object
- Rule: `program:json-is-versioned`

```json
{ "schema_version": 1 }
```

### An error with `--json`

- Stream: stderr
- Format: one JSON object
- Rule: `program:json-errors-are-objects`

```json
{ "schema_version": 1, "error": { "kind": "unknown-service", "message": "no service has the name nope", "remediation": "agents-bunker service list" } }
```

## Error codes

| Code                 | Stream | Exit code | Condition                                                                                   | Rule                              |
| -------------------- | ------ | --------- | ------------------------------------------------------------------------------------------- | --------------------------------- |
| `usage`              | stderr | `64`      | A flag or an argument is wrong                                                              | `program:json-errors-are-objects` |
| `unknown-service`    | stderr | `64`      | No enabled service has the name                                                             | `program:json-errors-are-objects` |
| `unknown-entry`      | stderr | `64`      | No catalog entry has the name                                                               | `program:json-errors-are-objects` |
| `not-a-repository`   | stderr | `64`      | The folder is not in a git repository                                                       | `program:json-errors-are-objects` |
| `unsupported-system` | stderr | `69`      | The system is not Linux with systemd, or a program that it needs, such as `git`, is missing | `program:linux-with-systemd-only` |
| `gateway-down`       | stderr | `69`      | The gateway does not run                                                                    | `program:json-errors-are-objects` |
| `service-failed`     | stderr | `69`      | The service did not give the expected answer                                                | `program:json-errors-are-objects` |
| `jail-failed`        | stderr | `70`      | The jail cannot start                                                                       | `program:json-errors-are-objects` |
| `refused-in-jail`    | stderr | `77`      | The command runs on the host only                                                           | `program:json-errors-are-objects` |
| `needs-a-yes`        | stderr | `77`      | No terminal is attached and no flag answers                                                 | `program:json-errors-are-objects` |
| `token-exists`       | stderr | `77`      | The service already has a stored token                                                      | `program:json-errors-are-objects` |
| `invalid-config`     | stderr | `78`      | The configuration or a catalog file holds an error                                          | `program:json-errors-are-objects` |
| `old-config-format`  | stderr | `78`      | The configuration has an older format                                                       | `program:json-errors-are-objects` |
| `output-failed`      | stderr | `69`      | The program cannot write its output                                                         | `program:exit-codes-are-fixed`    |
