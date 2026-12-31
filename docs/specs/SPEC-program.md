# Program Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`program:agent-holds-no-credential` — An agent holds no credential of a service](#programagent-holds-no-credential--an-agent-holds-no-credential-of-a-service)
  - [`program:state-folder-is-closed` — The state folder is closed to a session](#programstate-folder-is-closed--the-state-folder-is-closed-to-a-session)
  - [`program:terminal-takes-no-input-from-the-jail` — The terminal takes no input from the jail](#programterminal-takes-no-input-from-the-jail--the-terminal-takes-no-input-from-the-jail)
  - [`program:exit-codes-are-fixed` — Exit codes are fixed](#programexit-codes-are-fixed--exit-codes-are-fixed)
  - [`program:help-on-every-command` — Every command prints its help](#programhelp-on-every-command--every-command-prints-its-help)
  - [`program:json-is-versioned` — Machine output is one versioned object](#programjson-is-versioned--machine-output-is-one-versioned-object)
  - [`program:json-errors-are-objects` — A machine error is one object](#programjson-errors-are-objects--a-machine-error-is-one-object)
  - [`program:an-error-names-its-next-step` — An error names its next step](#programan-error-names-its-next-step--an-error-names-its-next-step)
  - [`program:output-holds-no-secret` — No output holds a secret](#programoutput-holds-no-secret--no-output-holds-a-secret)
  - [`program:no-name-controls-the-terminal` — No name controls the terminal](#programno-name-controls-the-terminal--no-name-controls-the-terminal)
  - [`program:linux-with-systemd-only` — The program runs on Linux with systemd](#programlinux-with-systemd-only--the-program-runs-on-linux-with-systemd)
  - [`program:simplicity-wins-with-a-stated-risk` — The simpler form wins, with its risk stated](#programsimplicity-wins-with-a-stated-risk--the-simpler-form-wins-with-its-risk-stated)
- [Unenforced](#unenforced)

<!--TOC-->

## Purpose

Rules that hold for every command of `agents-bunker`: the exit codes, the machine output, the errors, the supported system, and how the project weighs protection against ease of use. `agents-bunker` runs a coding agent in a jail that shows it only the allowed files, and serves the network services of the user through a gateway that holds every credential. The goals, the non-goals, and the feature inventory are in [the overview](./SPEC-program/overview.md). The shared interface is in [the interface contract](./SPEC-program/interface-contract.md).

## Requirements

### `program:agent-holds-no-credential` — An agent holds no credential of a service

The program MUST give an agent the use of each enabled service with no credential of that service inside the jail.

#### Scenario: An agent searches for a token

- GIVEN GitHub is an enabled service with a working token
- WHEN a command in the jail runs `gh api user`, and then reads its environment, every file that it can open, and the environment of every process. In a second test, with no gateway, a command reads the variables and the arguments of the processes of its session, and each file of `/run`, `/tmp`, and the home folder
- THEN `gh api user` succeeds, and in each test, the command finds no GitHub token

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=program::agent_holds_no_credential) | test(=program::session_shows_no_planted_secret)'`

### `program:state-folder-is-closed` — The state folder is closed to a session

The jail MUST show nothing of `$XDG_STATE_HOME/agents-bunker/`, which holds the stored tokens.

Before each start, the program creates `$XDG_STATE_HOME/agents-bunker/` with mode 0700. Where it cannot, for example because a link on the way leads to nothing, the start stops by `jail:failed-start-runs-nothing`, and stderr names the path. The program does not create the target of such a link. Where `$XDG_STATE_HOME/agents-bunker/` is inside a writable folder of the host, no command in the jail can rename or remove it or a folder there that leads to it, by `jail:read-only-inside-writable`. That rule also says where a link on the way stops the start. Otherwise a command can read a token that the host stores later. The user documentation says that a session protects only the configuration folder, the data folder, and the state folder of its own `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, and `XDG_STATE_HOME`. So the user starts each session and each gateway with the values of the setup, and sets none of them for a single project. Where the data folder or the state folder is in a projects folder and not at its default place, no session starts, by `jail:links-stay-links`.

#### Scenario: A token in a usual session

- GIVEN no list of the configuration names `~/.local` or a path in it, and `$XDG_STATE_HOME/agents-bunker/` does not exist
- WHEN the user starts a session, the host then stores a token, and a command lists and reads everything below `$XDG_STATE_HOME/agents-bunker/`. A command in a second session, which starts after that, does the same
- THEN the folder has the mode 0700 on the host, and each command finds nothing

#### Scenario: A folder that does not exist yet, below a protected one

- GIVEN a service has a stored token, the folder of the sessions of Codex does not exist, `jail.write` holds `~/.local/`, and `jail.protected` holds `~/.local/state/` and `~/.local/share/`
- WHEN a session of Codex starts, writes one file into `$CODEX_HOME` and one into `~/.local/share`, and reads everything below `$XDG_STATE_HOME/agents-bunker/`
- THEN the first file is on the host, the second write fails, and the read shows no token

#### Scenario: A home folder that a session writes

- GIVEN `jail.write` holds `~/`, which holds `~/.gitconfig` and `~/.config/git`, and `~/.local/state` does not exist
- WHEN the user starts a session, a command renames `~/.local`, the host then stores a token, and a command reads everything below `~/.local`
- THEN the session starts, the rename fails, and the read shows no token

#### Scenario: A state folder behind a link to nothing

- GIVEN `~/.local/state` is a link to a folder that does not exist
- WHEN the user runs `agents-bunker run -- true`, then `agents-bunker gateway run`, and then this command again with `HOME` set to a folder that does not exist
- THEN the first exit code is 70 and the second one is 69, and stderr names `~/.local/state` both times. The third one is 78, and stderr names `HOME`. No command ran, and neither the target of the link nor the folder of `HOME` exists

#### Scenario: A data folder in a project

- GIVEN `~/Projects/a` and `~/Projects/b` are repositories, and a made-up login stands in `agents-bunker/clients/codex/data/` below `~/Projects/a/.data` and below `~/.local/share`
- WHEN the user sets `XDG_DATA_HOME` to `~/Projects/a/.data`, and starts in `a` and in `b` a command that reads the first login. The user then unsets it, sets `XDG_STATE_HOME` to `~/Projects/a/.state`, which does not exist, and starts `true` in `b`. At the end, the user unsets this variable too, sets `jail.projects` to `["~/"]`, and starts in `b` a command that reads the second login
- THEN the first two exit codes are 78, stderr names the variable, its value, and both ways out, and no command ran. The start with `XDG_STATE_HOME` ends the same way, and `~/Projects/a/.state` still does not exist. The last session starts, and its read fails

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=program::state_folder_is_closed) | test(=program::state_folder_stays_closed_below_a_protected_folder) | test(=program::state_folder_stays_closed_in_a_writable_home) | test(=program::state_folder_behind_a_link_to_nothing_stops_the_start) | test(=program::data_folder_in_a_project_stops_the_start)'`

### `program:terminal-takes-no-input-from-the-jail` — The terminal takes no input from the jail

The jail MUST refuse each request of a command that asks the kernel to put input into the terminal of the host, also where the kernel setting `dev.tty.legacy_tiocsti` is `1`.

Where that setting is `0`, the command keeps the terminal in which the session started. When the size of its window changes, the command learns the new size, and the interrupt key of the user reaches it. A command that leaves the terminal in its normal mode can end on that key with no time to save, because the 30 seconds of `jail:stop-signal-reaches-the-command` do not cover this key. On a text console, the refusal holds from Linux 6.7. The user documentation states both limits, and what a session loses where the setting is `1`.

This rule does not cover a terminal that takes commands from the output of a program. The user documentation says that a session can start a program on the host through such a terminal. It says that the control sequences in that output reach the terminal unchanged, and that a kitty with `allow_remote_control` set to `yes` carries out each command in them with no question. For kitty, it names as the way out `allow_remote_control` set to `no` or `socket-only`, and `allow_cloning` set to `ask` or `no`. With `allow-passthrough` of tmux set to `on` or `all`, the output of a session also reaches a kitty around it, and the way out is `off`. GNU screen with support for several users possibly takes such commands too, and the way out is its access list for the pseudo-user `:window:`. All of this comes from the public documentation and is not measured.

Where the command keeps the terminal, ctrl-z works as with no jail, in both modes of `jail.processes`, also where a script starts the session, with one limit. Where the command stops its whole process group, the shell of the user shows its prompt, and `fg` continues the command. Where a command stops only itself, as `suspend` of a shell does, the shell of the user shows no prompt. In the normal mode of the terminal, ctrl-z always stops the whole group, and Claude Code and Codex stop theirs. The user documentation states this limit. The user documentation says that a session shares this terminal. So a command can make another job of the terminal the foreground job and end it with the interrupt key.

#### Scenario: A command types for the user

- GIVEN a session runs in a terminal of the host, and `dev.tty.legacy_tiocsti` is `1`
- WHEN a command in the jail asks the kernel to put `id` and a line end into the input of that terminal
- THEN the request fails, and the shell of the host receives nothing

#### Scenario: A new window size

- GIVEN a command in the jail runs in a terminal of the host, and `dev.tty.legacy_tiocsti` is `0`
- WHEN the user changes the size of the window
- THEN the command receives SIGWINCH, and the terminal gives it the new size

#### Scenario: Ctrl-z behind a script

- GIVEN a script with no `exec` starts a session, `dev.tty.legacy_tiocsti` is `0`, and the command stops its whole process group on ctrl-z
- WHEN the user presses ctrl-z and then types `fg`, once with `see` and once with `manage`
- THEN the shell shows its prompt each time, and the command goes on

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=program::terminal_takes_no_input_from_the_jail) | test(=program::ctrl_z_works_behind_a_script)'`

### `program:exit-codes-are-fixed` — Exit codes are fixed

When a command of the program ends, the program MUST exit with the code that the [interface contract](./SPEC-program/interface-contract.md#exit-codes) names for the result.

`agents-bunker run` exits with the status of the command that it ran, once that command started.

#### Scenario: A script reads a usage error

- GIVEN no command has the flag `--nope`
- WHEN the user runs `agents-bunker status --nope`
- THEN the exit code is 64

Verify: `cargo nextest run --test acceptance -E 'test(=program::exit_codes_are_fixed)'`

### `program:help-on-every-command` — Every command prints its help

When the user passes `--help` or `-h` to a command, the program MUST print the usage of that command on stdout and exit with 0.

`agents-bunker help` does the same for the program itself. With no command, the program prints its usage on stderr and exits with 64.

#### Scenario: Help on a broken configuration

- GIVEN the configuration holds an error
- WHEN the user runs `agents-bunker service list --help`, and then the same command with `-h`
- THEN the usage of `service list` is on stdout both times, and each exit code is 0

Verify: `cargo nextest run --test acceptance -E 'test(=program::help_on_every_command)'`

### `program:json-is-versioned` — Machine output is one versioned object

When the user passes `--json` to a command that reads, the program MUST print one JSON object on stdout with the field `schema_version` set to 1.

`catalog view` and `config migrate` print a TOML file and have no `--json`. Of the setup, only `setup --print` and `setup skills --print` have it.

A field keeps its name and its type for as long as `schema_version` stays the same. A new field leaves that number as it is, so a reader ignores a field that it does not know.

#### Scenario: A script reads the state

- GIVEN the gateway runs
- WHEN a script runs `agents-bunker status --json`
- THEN stdout holds one JSON object, its field `schema_version` is 1, and stdout holds nothing else

Verify: `cargo nextest run --test acceptance -E 'test(=program::json_is_versioned)'`

### `program:json-errors-are-objects` — A machine error is one object

If a command with `--json` fails, then the program MUST print one JSON object on stderr with an `error` that holds `kind`, `message`, and `remediation`.

#### Scenario: A script asks for an unknown service

- GIVEN no service has the name `nope`
- WHEN a script runs `agents-bunker service test nope --json`
- THEN stderr holds an object whose `error.kind` is `unknown-service`, and stdout is empty

Verify: `cargo nextest run --test acceptance -E 'test(=program::json_errors_are_objects)'`

### `program:an-error-names-its-next-step` — An error names its next step

If a command fails, then the program MUST name the cause and the next step of the user.

#### Scenario: The gateway does not run

- GIVEN GitHub is enabled and the gateway is stopped
- WHEN the user runs `agents-bunker service test github`
- THEN stderr says that the gateway does not run and names a command that starts it, and the exit code is 69

Verify: `cargo nextest run --test acceptance -E 'test(=program::an_error_names_its_next_step)'`

### `program:output-holds-no-secret` — No output holds a secret

The program MUST print the source of a secret in place of its value in each output, log, and error. The answer 503 of `tokens:service-with-no-token-says-so` prints neither, except for `ssh-add <key>`, by `services:locked-key-comes-from-the-ssh-agent`.

The one exception is the error output of a command under `logins.<agent>`, which passes unchanged, by `tokens:agent-login-has-a-source`. The user documentation says that such a command must print its secret only to the standard output.

#### Scenario: An error about a token

- GIVEN the forge refuses the token of GitHub
- WHEN the user runs `agents-bunker service test github --json`
- THEN the output names the source of the token, and no part of the token is in stdout, in stderr, or in the journal

Verify: `cargo nextest run --test acceptance -E 'test(=program::output_holds_no_secret)'`

### `program:no-name-controls-the-terminal` — No name controls the terminal

The program MUST NOT write a control character of a name or a value as it is into a message, the output of a command, its log, or an answer that the gateway writes itself, such as a refusal.

Each name and each value counts, wherever it comes from, such as a file or a folder that a session made, an argument of the caller, a text of the configuration, or an error of another program that a message quotes. The control characters are ESC and each other one below U+0020, DEL, and U+0080 to U+009F. A visible form, such as `\u001b`, stands in place of each one. In the message on a wrong argument or option, a control sequence of the caller can be left out in its place. A line feed or a tab inside a name or a value counts too, and those that the program puts between its own lines and fields do not. A byte that is not valid UTF-8 counts too. In JSON and TOML, a field that holds one name or value, such as `context.project`, still gives a reader the same value, except for such a byte. In a text for the user, such as `message`, the visible form stays after decoding.

This rule does not cover what `bwrap` or the command in the jail writes by itself, what rclone writes by itself into the log of the gateway, and the error output of a command under `logins.<agent>`, which stays unchanged by `tokens:agent-login-has-a-source`. It also does not cover the text of a file that a command prints as it is, such as `agents-bunker catalog view`, and an answer of a service that the gateway passes on.

#### Scenario: A folder with control characters in its name

- GIVEN a folder outside `jail.projects` and in no repository has a name that holds ESC, DEL, U+009B, and a line feed
- WHEN the user runs `agents-bunker run -- true` in it, and then `agents-bunker config list --json`
- THEN the first exits with 70, and stderr names the folder. Neither output holds one of these characters of the name as it is, and a reader of the JSON gets the exact path from `context.project`

Verify: `cargo nextest run --test acceptance -E 'test(=program::no_name_controls_the_terminal)'`

### `program:linux-with-systemd-only` — The program runs on Linux with systemd

If the host is not Linux with a systemd user manager, then the program MUST stop each command on the host with exit code 69 and name what is missing, except `doctor`, each form of the help, and `--version`.

In the jail, no command needs the user manager. The user documentation says that the default of `jail.processes` needs Linux 6.12 with Landlock on, and that a host with an older kernel or with Landlock off needs `manage`, by `jail:network-and-processes-are-shared`. It also says what this costs there: a session can end each program of the user and reach the abstract sockets of the host.

#### Scenario: A host with no user manager

- GIVEN a Linux host where no systemd user manager runs
- WHEN the user runs `agents-bunker setup`
- THEN stderr names systemd as missing, the exit code is 69, and no file changed

Verify: `cargo nextest run --test acceptance -E 'test(=program::linux_with_systemd_only)'`

### `program:simplicity-wins-with-a-stated-risk` — The simpler form wins, with its risk stated

Where a stricter protection makes the program harder to use, the project MUST take the simpler form and list the accepted risk in its user documentation.

The list holds at least the shared network, also with a terminal or a debugger that takes commands over TCP, the shared process table, and the login files that an agent needs in the jail.

The network stays open, and the user decides what a session sees. A session can send each file that it can read to any server that the host reaches, and it reaches each server on `127.0.0.1`. By default, it can read all projects, `.env` files included, by `write-set:projects-are-read-only`. So the user hides what must stay private, for example with `!.env` and `!*.key` in `jail.show`, by `jail:user-extends-the-layout`. `agents-bunker doctor` names each readable file in a projects folder whose name matches `doctor.secret_names`, by default no `*.key` file, and shows the line to add. A hidden file is hidden from each program that the agent runs too, so a test that needs it fails.

The list also holds one risk of each session: the host can later start or trust a file that a session wrote. Examples are a build script of the project and a file that a setting of git names, such as an included one. A start file of the shell is an example too, where a session can write its real place, in a writable home folder or behind a link. A program that a session put into a folder of the `PATH` can also start outside the jail, by `agents-bunker` or by the user. This includes the command that reads a secret. Where a link in the git folder of the user leads to a folder, a session can change a file behind a further link in that folder. In a writable home folder, a command can possibly also replace `~/.config` with the git settings in it, where `AGENTS_BUNKER_CONFIG_FILE` names a file in another place and the configuration folder holds no file. The documentation advises to look at the changes of a session before the host uses them, to keep each folder that a session can write, and each relative folder, such as `.`, out of the `PATH`, and to give the `command` of a secret source with its full path. It also says to keep the git settings, and each file that they name, outside the folders that a session can write, or to close such a file with a `!` line of `jail.write`, and not to make the home folder writable. The program reads no git setting for this.

Two more risks come from links. Where a path of the configuration or of a catalog file leads through a link into a project, a session in that project can lead the path to another folder. A line of `show` or `write` opens nothing behind a link below a projects folder, by `jail:links-stay-links`. A read that gives only a name or a yes or no, such as that of `agents-bunker doctor agents`, can follow a link of a session.

The list also says that each protection of a place behind a link counts for the place at the start of the session. Where the host points the link to a new place, that place can have no protection until the next start.

#### Scenario: A private process table

- GIVEN a private process table hides other processes, and it breaks tools that find a session by its process id
- WHEN the project chooses the form of the jail
- THEN the jail shares the process table of the host, and the documentation lists that risk

Verify: reviewer confirms that the user documentation lists each accepted risk with its reason

## Unenforced

| Rule                                         | Reviewer confirms                                               |
| -------------------------------------------- | --------------------------------------------------------------- |
| `program:simplicity-wins-with-a-stated-risk` | The user documentation lists each accepted risk with its reason |
