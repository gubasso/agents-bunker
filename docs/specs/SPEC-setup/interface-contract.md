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

The other commands of `setup` are `setup token` and `setup skills`, each in the contract of its domain.

## File formats

### The files that setup creates

- Encoding and syntax: as the reader of each file needs it
- Rule: `setup:setup-makes-a-host-ready`

| Path                                                                                                                                                 | Holds                                                                                                          |
| ---------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------- |
| `$XDG_CONFIG_HOME/agents-bunker/config.toml`                                                                                                         | A first configuration with `version = 1`, only where none exists                                               |
| `$XDG_CONFIG_HOME/systemd/user/agents-bunker.service`                                                                                                | The background service of the gateway                                                                          |
| `$XDG_CONFIG_HOME/systemd/user/agents-bunker-update.path`                                                                                            | The path unit that watches the program file, by `setup:update-restarts-the-gateway`                            |
| `$XDG_CONFIG_HOME/systemd/user/agents-bunker-update.service`                                                                                         | The small service that the path unit starts. It starts the service of the gateway again                        |
| `$XDG_DATA_HOME/agents-bunker/uninstall.sh`                                                                                                          | The script of the uninstall for `sh`, mode 0700                                                                |
| the skill folders of each configured agent                                                                                                           | Both skills, by the contract of the skills                                                                     |
| each missing writable path that `setup:setup-makes-a-host-ready` names, except a login file of the host that an agent file names under `login.files` | An empty folder for a line that ends in `/`, or an empty file for each other one                               |
| `$XDG_STATE_HOME/agents-bunker/`                                                                                                                     | The stored tokens, the list of the setup, and `requests/` for an upload that waits for its decision, mode 0700 |
| `$XDG_DATA_HOME/agents-bunker/clients/`                                                                                                              | The folders of `session.folders`, mode 0700                                                                    |

The service file of the gateway also sets `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, and `XDG_STATE_HOME` to the values that count for the setup, because the systemd user manager possibly does not have them. The gateway and the replacement of the skills so use the same folders as the setup. The service gives the gateway more than 30 seconds for a stop. At a stop, systemd signals only the gateway. The gateway ends each program that it started, such as rclone, after the open requests or the 30 seconds, and systemd kills what is left.

A path unit starts only a unit that does not run, by the public manual of systemd. So the unit `agents-bunker-update.path` starts `agents-bunker-update.service`, and this one runs `systemctl --user try-restart agents-bunker.service`, which starts a service again only where it runs. It does so only where the program file is there and can be executed. How a path unit behaves with a link and with a file that an installer replaces is not measured.

### `$XDG_STATE_HOME/agents-bunker/created.txt`

- Encoding and syntax: the list of the setup, UTF-8 text with one line for each file, mode 0600
- Rule: `setup:never-replace-a-file`, `setup:uninstall-works-without-the-program`, and `skills:skills-match-the-program`

A line holds the version of the program that wrote the file, a space, the SHA-256 of the file in lowercase hexadecimal digits, a space, and the full path up to the end of the line. The path is the real one at the time of the setup, with each variable filled in and each link resolved. So for an agent whose folder comes from a variable, the value of the caller of the setup counts. One more line holds the word `program`, a space, and the path of the program as the service names it. A file whose path has a line break is not written, and stderr names it.

The list names the service file, the two files of the update, the script, and each file of an installed skill, each one only where the program wrote it or took it over by `setup:never-replace-a-file`. It names no configuration file, no stored token, and no writable path of the jail.

`agents-bunker setup`, `agents-bunker setup skills`, and the replacement of the skills at the start of the gateway write this list, each one after its files. Each one changes only the lines of the files that it wrote or took over, and keeps each other line, also that of a missing file. A file of a skill that a new version does not have goes, with its line. Each one replaces the list in one step. It first takes a lock on the folder of the list, reads the list again, and holds the lock until the new list is in place. So two of them at the same time lose no line. Setup takes the lock after the yes and gives it back before it starts the gateway. Setup waits for the lock for at most 10 seconds, and then exits with 69. The replacement of the skills waits for the lock inside its 5 seconds, and otherwise leaves the skills for the next start. It writes no list where none exists.

The script holds the real full path of the list and of the folder of the stored tokens, as the setup saw them. Where one of the two folders, or a folder on the way, became a link, the script removes no token and names the folder. So another value of `XDG_STATE_HOME` at the uninstall changes nothing.

### The ways of the uninstall

- Encoding and syntax: what the script does with the program, in this order
- Rule: `setup:uninstall-works-without-the-program`

| Where the program is                                                                    | What the script does                                             |
| --------------------------------------------------------------------------------------- | ---------------------------------------------------------------- |
| a file that `cargo install --list` names for the root folder of the path                | `cargo uninstall` for this root folder                           |
| a program that `nix profile list` names                                                 | `nix profile remove`, with the option that turns on this command |
| a plain file, reached through no link, in `~/.local/bin/`, `~/.cargo/bin/`, or `~/bin/` | removes the file                                                 |
| each other place                                                                        | names the path, removes nothing there                            |

A tool that is not on the host lists nothing. The exit code is 0 where each step passed, also where a file or the program stays by this table, 77 after a no or with no terminal, and 69 where a step failed. The facts on cargo, Nix, and systemd come from their public pages and are not measured.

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
