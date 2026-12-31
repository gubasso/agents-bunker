# Setup interface contract

The public interface of `SPEC-setup.md`.

## Commands and flags

| Command                         | Flag or argument | Value | Default | Rule                                           |
| ------------------------------- | ---------------- | ----- | ------- | ---------------------------------------------- |
| `agents-bunker setup`           | `--yes`          | none  | off     | `setup:setup-shows-its-changes-first`          |
| `agents-bunker setup`           | `--check`        | none  | off     | `setup:setup-shows-its-changes-first`          |
| `agents-bunker setup`           | `--print`        | none  | off     | `setup:user-decides-where-the-setup-lands`     |
| `agents-bunker uninstall`       | `--yes`          | none  | off     | `setup:uninstall-leaves-the-files-of-the-user` |
| `agents-bunker gateway run`     | none             | none  | none    | `setup:gateway-starts-with-the-session`        |
| `agents-bunker gateway restart` | none             | none  | none    | `setup:update-restarts-the-gateway`            |
| `agents-bunker status`          | none             | none  | none    | `setup:status-names-each-listener`             |

The other commands of `setup` are `setup token` and `setup skills`, each in the contract of its domain.

## File formats

### The files that setup creates

- Encoding and syntax: as the reader of each file needs it
- Rule: `setup:setup-makes-a-host-ready`

| Path                                                                                                                                                 | Holds                                                                                                                                                         |
| ---------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `$XDG_CONFIG_HOME/agents-bunker/config.toml`                                                                                                         | A first configuration with `version = 1`, only where none exists                                                                                              |
| `$XDG_CONFIG_HOME/systemd/user/agents-bunker.service`                                                                                                | The background service of the gateway. It runs `agents-bunker gateway run`                                                                                    |
| `$XDG_CONFIG_HOME/systemd/user/agents-bunker-update.path`                                                                                            | The path unit that watches the program file, by `setup:update-restarts-the-gateway`                                                                           |
| `$XDG_CONFIG_HOME/systemd/user/agents-bunker-update.service`                                                                                         | The small service that the path unit starts. It runs `agents-bunker gateway restart`, with the path of the program that the service file of the gateway names |
| `$XDG_DATA_HOME/agents-bunker/uninstall.sh`                                                                                                          | The script of the uninstall for `bash`, mode 0700                                                                                                             |
| the skill folders of each configured agent                                                                                                           | Both skills, by the contract of the skills                                                                                                                    |
| each missing writable path that `setup:setup-makes-a-host-ready` names, except a login file of the host that an agent file names under `login.files` | An empty folder for a line that ends in `/`, or an empty file for each other one                                                                              |
| `$XDG_STATE_HOME/agents-bunker/`                                                                                                                     | The stored tokens, the list of the setup, `gateway.lock` of the gateway, mode 0600, and `requests/` for an upload that waits for its decision, mode 0700      |
| `$XDG_DATA_HOME/agents-bunker/clients/`                                                                                                              | The folders of `session.folders`, mode 0700                                                                                                                   |

The service file of the gateway also sets `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, and `XDG_STATE_HOME` to the values that count for the setup, because the systemd user manager possibly does not have them. The gateway and the replacement of the skills so use the same folders as the setup. The service gives the gateway more than 30 seconds for a stop. At a stop, systemd signals only the gateway. The gateway ends each program that it started, such as rclone, after the open requests or the 30 seconds, and systemd kills what is left.

The service of the gateway has `Wants=agents-bunker-update.path`, so it starts the path unit, and a missing path unit stops nothing. The path unit has `PartOf=agents-bunker.service`, so it stops and starts again with the service. It also has `StartLimitIntervalSec=0`, because each new start after a crash starts it again too, and the start limit of systemd otherwise ends it. The service of the gateway keeps its own start limit. No unit has a condition on the program file.

`agents-bunker gateway run` runs the gateway in the foreground until a stop signal, which is SIGTERM, SIGHUP, or Ctrl+C, and then exits with 0. A stop signal of the terminal reaches no program that the gateway started. It writes its log to stderr, and systemd puts it into the journal. An error or an older format in the configuration does not end it, by `setup:gateway-refuses-a-broken-start`. A wrong value of `HOME` or of an `XDG` variable ends it with 78, because only a new start can change it. Where the system gives it no event loop or no signal handler, for example with no free descriptor, it exits with 69 and prints the reason of the system. A port or a socket that another program holds does not end it, and stays with that program, by `setup:status-names-each-listener`.

Where the state folder is missing, the command creates it with the mode 0700. Where it cannot, for example because a link leads to nothing, it exits with 69, names the path, and does not create the target of the link. For the check of `gateway:one-local-port-per-service`, the real folder counts, also behind a link. A gateway that ended does not count, also after SIGKILL and where a program that it started still runs. This check uses a lock on `gateway.lock`, a file that stays there after the end of a gateway, and not the lock of the list, so a gateway that runs keeps that lock from no other command.

`agents-bunker gateway restart` runs `systemctl --user reset-failed` for the three units in one call, and then `systemctl --user restart agents-bunker.service`, also where the first call fails. The first call clears the start limit, so a good program starts directly after a bad one. The command reads no configuration, so an older format or an error there does not stop it. The exit code is 0 where systemd started the service, and 69 where the second call fails, as `gateway-down`. Where the service file is missing, the message names the two commands of `setup:update-restarts-the-gateway`.

### `$XDG_STATE_HOME/agents-bunker/created-files`

- Encoding and syntax: the list of the setup, in the form of `sha256sum`, UTF-8 text with one line for each file, mode 0600
- Rule: `setup:never-replace-a-file`, `setup:uninstall-leaves-the-files-of-the-user`, `setup:uninstall-works-without-the-program`, and `skills:skills-match-the-program`

A line holds the SHA-256 of the file in 64 lowercase hexadecimal digits, two spaces, and the full path up to the end of the line. The path has each variable filled in, no `//`, no `.` or `..` part, and no link resolved, because the script compares it with the values of the `XDG` variables. So for an agent whose folder comes from a variable, the value of the caller of the setup counts. A file whose path has a control character is not written, and stderr names it, because the script deletes nothing where the list has such a line.

The list names the service file, the two files of the update, the script, and each file of an installed skill, each one only where the program wrote it or took it over by `setup:never-replace-a-file`. It names no configuration file, no stored token, and no writable path of the jail.

`agents-bunker setup`, `agents-bunker setup skills`, `agents-bunker uninstall`, and the replacement of the skills at the start of the gateway write this list, each one after its files. Each one changes only the lines of the files that it wrote, took over, or removed, and keeps each other line, also that of a missing file. A file of a skill that a new version does not have goes, with its line. Each one replaces the list in one step. It first takes a lock on the folder of the list, reads the list again, and holds the lock until the new list is in place. So two of them at the same time lose no line. Setup takes the lock after the yes and gives it back before it starts the gateway. The uninstall takes it after the end of the gateway. Each of them waits for the lock for at most 10 seconds, and then exits with 69. The replacement of the skills waits for the lock inside its 5 seconds, and otherwise leaves the skills for the next start. It writes no list where none exists.

## Machine output

### `agents-bunker setup --print --json`

- Stream: stdout
- Format: one JSON object with `files[]`, each with `path`, `mode`, and `content`. `setup skills` prints the same object with `--print`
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
