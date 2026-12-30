# Program interface contract

The shared interface of every command. Each entry serves the rule of `SPEC-program.md` that its `Rule` column names.

## Commands and flags

| Command                                                                      | Flag or argument | Value | Default                        | Rule                            |
| ---------------------------------------------------------------------------- | ---------------- | ----- | ------------------------------ | ------------------------------- |
| `agents-bunker`                                                              | none             | none  | prints the usage, exit code 64 | `program:help-on-every-command` |
| `agents-bunker`                                                              | `--version`      | none  | off                            | `program:help-on-every-command` |
| `agents-bunker help`                                                         | none             | none  | none                           | `program:help-on-every-command` |
| each command                                                                 | `--help`, `-h`   | none  | off                            | `program:help-on-every-command` |
| each command that reads, `setup --print` and `setup skills --print` included | `--json`         | none  | off                            | `program:json-is-versioned`     |

## Exit codes

| Code | Meaning                                                                                                                                                                                                                                                 | Rule                           |
| ---- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------ |
| `0`  | The command did what it names                                                                                                                                                                                                                           | `program:exit-codes-are-fixed` |
| `1`  | A soft check warned under `--strict`                                                                                                                                                                                                                    | `program:exit-codes-are-fixed` |
| `64` | The usage is wrong                                                                                                                                                                                                                                      | `program:exit-codes-are-fixed` |
| `69` | The system, a program of the host, a service, or the gateway is not available, or the program cannot write a file or a folder, or cannot read its own list, or another gateway runs already, or the kernel refuses to protect the memory of the gateway | `program:exit-codes-are-fixed` |
| `70` | The jail cannot start, also where a program that `agents-bunker run` needs is missing                                                                                                                                                                   | `program:exit-codes-are-fixed` |
| `74` | The program cannot write its output. A closed pipe changes no exit code                                                                                                                                                                                 | `program:exit-codes-are-fixed` |
| `77` | The program refuses the command here, or the user declined                                                                                                                                                                                              | `program:exit-codes-are-fixed` |
| `78` | The configuration or a variable that the program reads holds an error, or a hard check failed                                                                                                                                                           | `program:exit-codes-are-fixed` |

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

This table is complete. Each error with `--json` has one of these codes as its `kind`. A `doctor` that ran its checks prints its own object, also with the exit code 78 or 1.

| Code                 | Stream | Exit code | Condition                                                                                                              | Rule                              |
| -------------------- | ------ | --------- | ---------------------------------------------------------------------------------------------------------------------- | --------------------------------- |
| `usage`              | stderr | `64`      | A flag or an argument is wrong                                                                                         | `program:json-errors-are-objects` |
| `unknown-service`    | stderr | `64`      | No enabled service has the name                                                                                        | `program:json-errors-are-objects` |
| `unknown-entry`      | stderr | `64`      | No catalog entry has the name                                                                                          | `program:json-errors-are-objects` |
| `unsupported-system` | stderr | `69`      | The system is not Linux with systemd                                                                                   | `program:linux-with-systemd-only` |
| `missing-program`    | stderr | `69`      | A program of the host that the command needs, such as `git`, is missing. `agents-bunker run` gives `70` in place of it | `program:json-errors-are-objects` |
| `gateway-down`       | stderr | `69`      | The gateway does not run                                                                                               | `program:json-errors-are-objects` |
| `service-failed`     | stderr | `69`      | The service did not give the expected answer                                                                           | `program:json-errors-are-objects` |
| `write-failed`       | stderr | `69`      | The program cannot create, change, or remove a file or a folder, for example during the setup                          | `program:json-errors-are-objects` |
| `jail-failed`        | stderr | `70`      | The jail cannot start                                                                                                  | `program:json-errors-are-objects` |
| `refused-in-jail`    | stderr | `77`      | The program refuses this command inside the jail                                                                       | `program:json-errors-are-objects` |
| `needs-a-yes`        | stderr | `77`      | A change waits for a yes and no terminal is attached, or the user declined                                             | `program:json-errors-are-objects` |
| `would-replace`      | stderr | `77`      | The command would replace a stored token                                                                               | `program:json-errors-are-objects` |
| `invalid-config`     | stderr | `78`      | The configuration, a catalog file, or a variable that the program reads holds an error                                 | `program:json-errors-are-objects` |
| `old-config-format`  | stderr | `78`      | The configuration has an older format                                                                                  | `program:json-errors-are-objects` |
| `output-failed`      | stderr | `74`      | The program cannot write its output                                                                                    | `program:exit-codes-are-fixed`    |
