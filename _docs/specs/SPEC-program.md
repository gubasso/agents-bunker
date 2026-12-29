# Program Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`program:agent-holds-no-credential` — An agent holds no credential of a service](#programagent-holds-no-credential--an-agent-holds-no-credential-of-a-service)
  - [`program:terminal-takes-no-input-from-the-jail` — The terminal takes no input from the jail](#programterminal-takes-no-input-from-the-jail--the-terminal-takes-no-input-from-the-jail)
  - [`program:exit-codes-are-fixed` — Exit codes are fixed](#programexit-codes-are-fixed--exit-codes-are-fixed)
  - [`program:help-on-every-command` — Every command prints its help](#programhelp-on-every-command--every-command-prints-its-help)
  - [`program:json-is-versioned` — Machine output is one versioned object](#programjson-is-versioned--machine-output-is-one-versioned-object)
  - [`program:json-errors-are-objects` — A machine error is one object](#programjson-errors-are-objects--a-machine-error-is-one-object)
  - [`program:an-error-names-its-next-step` — An error names its next step](#programan-error-names-its-next-step--an-error-names-its-next-step)
  - [`program:output-holds-no-secret` — No output holds a secret](#programoutput-holds-no-secret--no-output-holds-a-secret)
  - [`program:linux-with-systemd-only` — The program runs on Linux with systemd](#programlinux-with-systemd-only--the-program-runs-on-linux-with-systemd)
  - [`program:own-tools-come-from-safe-folders` — The program starts no tool that a session can write](#programown-tools-come-from-safe-folders--the-program-starts-no-tool-that-a-session-can-write)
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
- WHEN a command in the jail reads its environment, every file that it can open, and the environment of every process
- THEN it finds no GitHub token, and `gh api user` still succeeds

Verify: `cargo nextest run --test acceptance -E 'test(=program::agent_holds_no_credential)'`

### `program:terminal-takes-no-input-from-the-jail` — The terminal takes no input from the jail

The jail MUST refuse each request of a command that asks the kernel to put input into the terminal of the host, also where the kernel setting `dev.tty.legacy_tiocsti` is `1`.

Where that setting is `0`, the command keeps the terminal in which the session started. When the size of its window changes, the command learns the new size, and the interrupt key of the user reaches it. A command that leaves the terminal in its normal mode can end on that key with no time to save, because the 5 seconds of `jail:stop-signal-reaches-the-command` do not cover this key. On a text console, the refusal holds from Linux 6.7. The user documentation states both limits, and what a session loses where the setting is `1`.

#### Scenario: A command types for the user

- GIVEN a session runs in a terminal of the host, and `dev.tty.legacy_tiocsti` is `1`
- WHEN a command in the jail asks the kernel to put `id` and a line end into the input of that terminal
- THEN the request fails, and the shell of the host receives nothing

#### Scenario: A new window size

- GIVEN a command in the jail runs in a terminal of the host, and `dev.tty.legacy_tiocsti` is `0`
- WHEN the user changes the size of the window
- THEN the command receives SIGWINCH, and the terminal gives it the new size

Verify: `cargo nextest run --test acceptance -E 'test(=program::terminal_takes_no_input_from_the_jail)'`

### `program:exit-codes-are-fixed` — Exit codes are fixed

When a command of the program ends, the program MUST exit with the code that the [interface contract](./SPEC-program/interface-contract.md#exit-codes) names for the result.

`agents-bunker run` exits with the status of the command that it ran, once that command started.

#### Scenario: A script reads a usage error

- GIVEN no command has the flag `--nope`
- WHEN the user runs `agents-bunker status --nope`
- THEN the exit code is 64

Verify: `cargo nextest run --test acceptance -E 'test(=program::exit_codes_are_fixed)'`

### `program:help-on-every-command` — Every command prints its help

When the user passes `--help` to a command, the program MUST print the usage of that command on stdout and exit with 0.

With no command, the program prints its usage on stderr and exits with 64.

#### Scenario: Help on a broken configuration

- GIVEN the configuration holds an error
- WHEN the user runs `agents-bunker service list --help`
- THEN the usage of `service list` is on stdout, and the exit code is 0

Verify: `cargo nextest run --test acceptance -E 'test(=program::help_on_every_command)'`

### `program:json-is-versioned` — Machine output is one versioned object

When the user passes `--json` to a command that reads, the program MUST print one JSON object on stdout with the field `schema_version` set to 1.

`catalog view` and `config migrate` print a TOML file and have no `--json`. Of the setup, only `setup --print`, `setup skills --print`, and `setup tools` have it.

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
- THEN stderr says that the gateway does not run and names the command that starts it, and the exit code is 69

Verify: `cargo nextest run --test acceptance -E 'test(=program::an_error_names_its_next_step)'`

### `program:output-holds-no-secret` — No output holds a secret

The program MUST print the source of a secret in place of its value in each output, log, and error.

#### Scenario: An error about a token

- GIVEN the forge refuses the token of GitHub
- WHEN the user runs `agents-bunker service test github --json`
- THEN the output names the source of the token, and no part of the token is in stdout, in stderr, or in the journal

Verify: `cargo nextest run --test acceptance -E 'test(=program::output_holds_no_secret)'`

### `program:linux-with-systemd-only` — The program runs on Linux with systemd

If the host is not Linux with a systemd user manager, then the program MUST stop each command on the host with exit code 69 and name what is missing, except `doctor`, `--help`, and `--version`.

In the jail, no command needs the user manager.

#### Scenario: A host with no user manager

- GIVEN a Linux host where no systemd user manager runs
- WHEN the user runs `agents-bunker setup`
- THEN stderr names systemd as missing, the exit code is 69, and no file changed

Verify: `cargo nextest run --test acceptance -E 'test(=program::linux_with_systemd_only)'`

### `program:own-tools-come-from-safe-folders` — The program starts no tool that a session can write

When the program starts a command outside the jail, the program MUST look it up in a `PATH` without the folders that a session can write, and give the command that same `PATH`.

This holds for a tool that the program needs, such as `bwrap` or `git`, and for a command that the configuration names, such as the source of a secret. Each of them can start another program by its name.

The program leaves out each folder that is inside a folder of `jail.projects`, or inside a writable path of the configuration or of a catalog file in use. It also leaves out an empty or relative entry, because that entry names the current folder or a place in it. Where links lead to a folder or a tool, each place on the way counts.

Where no other folder holds a tool that the program needs, the tool counts as missing. `agents-bunker run` then exits with 70, and another command that cannot go on without it exits with 69. The message names the tool and each folder with that tool that the program skipped.

A full path in the configuration stays the choice of the user. The `PATH` in the jail and the one in the shell of the user stay as they are. A folder that stays can hold a link to a tool that a session can write. The program skips that tool, but a command that it started can still find it. The same holds for each program in the `command` of a secret, because the shell looks it up. The user documentation states these limits.

#### Scenario: A git in the project

- GIVEN the `PATH` of the caller starts with an empty entry and `~/Projects/foo/.venv/bin`, and `~/Projects/foo`, that folder, and a folder of the system each hold a program `git`
- WHEN the user runs `agents-bunker run -- true` in `~/Projects/foo`
- THEN the exit code is 0, and only the `git` of the system ran

#### Scenario: The only tool is in the project

- GIVEN `~/Projects/foo/bin` is the only folder of the `PATH` that holds a `bwrap`
- WHEN the user runs `agents-bunker run -- true` in `~/Projects/foo`
- THEN the exit code is 70, stderr names `bwrap` and that folder, and that `bwrap` did not run

#### Scenario: A link into the project

- GIVEN the only `bwrap` of the `PATH` is a link in `~/bin` to `~/Projects/foo/bin/bwrap`
- WHEN the user runs `agents-bunker run -- true` in `~/Projects/foo`
- THEN the exit code is 70, stderr names `bwrap` and `~/bin`, and that `bwrap` did not run

#### Scenario: The source of a secret

- GIVEN `services.jira.token` is `{ command = "pass show jira" }`, and the `PATH` of the gateway holds `~/Projects/foo/bin` before the folders of the system, both with a program `pass`
- WHEN an agent reads an issue of Jira
- THEN the request passes with the token of the `pass` of the system, and the `pass` of the project did not run

Verify: `cargo nextest run --test acceptance -E 'test(=program::own_tools_come_from_safe_folders)'`

### `program:simplicity-wins-with-a-stated-risk` — The simpler form wins, with its risk stated

Where a stricter protection makes the program harder to use, the project MUST take the simpler form and list the accepted risk in its user documentation.

The list holds at least the shared network, the shared process table, and the login files that an agent needs in the jail.

The list also holds one risk of each session: the host can later start or trust a file that a session wrote. Examples are a build script of the project, a program in a project folder of the `PATH`, and a file that a setting of git names, such as an included one. The documentation advises to look at the changes of a session before the host uses them, and to keep project folders out of the `PATH`. It also says to keep each file that the git settings name outside the folders that a session can write, or to list it under `jail.read_only`. The program reads no git setting for this.

#### Scenario: A private process table

- GIVEN a private process table hides other processes, and it breaks tools that find a session by its process id
- WHEN the project chooses the form of the jail
- THEN the jail shares the process table of the host, and the documentation lists that risk

Verify: reviewer confirms that the user documentation lists each accepted risk with its reason

## Unenforced

| Rule                                         | Reviewer confirms                                               |
| -------------------------------------------- | --------------------------------------------------------------- |
| `program:simplicity-wins-with-a-stated-risk` | The user documentation lists each accepted risk with its reason |
