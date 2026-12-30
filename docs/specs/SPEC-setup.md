# Setup Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`setup:setup-makes-a-host-ready` — Setup makes a host ready](#setupsetup-makes-a-host-ready--setup-makes-a-host-ready)
  - [`setup:setup-shows-its-changes-first` — Setup shows its changes first](#setupsetup-shows-its-changes-first--setup-shows-its-changes-first)
  - [`setup:setup-needs-no-root` — Setup needs no root](#setupsetup-needs-no-root--setup-needs-no-root)
  - [`setup:never-replace-a-file` — Setup never replaces a file](#setupnever-replace-a-file--setup-never-replaces-a-file)
  - [`setup:user-decides-where-the-setup-lands` — The user decides where the setup lands](#setupuser-decides-where-the-setup-lands--the-user-decides-where-the-setup-lands)
  - [`setup:setup-refuses-in-the-jail` — Setup refuses inside the jail](#setupsetup-refuses-in-the-jail--setup-refuses-inside-the-jail)
  - [`setup:setup-without-a-terminal-needs-yes` — Setup without a terminal needs a flag](#setupsetup-without-a-terminal-needs-yes--setup-without-a-terminal-needs-a-flag)
  - [`setup:second-run-changes-nothing` — A second run changes nothing](#setupsecond-run-changes-nothing--a-second-run-changes-nothing)
  - [`setup:encrypted-storage-warns-about-its-keys` — Encrypted storage warns about its keys](#setupencrypted-storage-warns-about-its-keys--encrypted-storage-warns-about-its-keys)
  - [`setup:status-names-each-listener` — Status names what runs](#setupstatus-names-each-listener--status-names-what-runs)
  - [`setup:removal-leaves-the-files-of-the-user` — A removal leaves the files of the user](#setupremoval-leaves-the-files-of-the-user--a-removal-leaves-the-files-of-the-user)
  - [`setup:gateway-starts-with-the-session` — The gateway starts at login and after a crash](#setupgateway-starts-with-the-session--the-gateway-starts-at-login-and-after-a-crash)
  - [`setup:gateway-refuses-a-broken-start` — The gateway does not start with a broken configuration](#setupgateway-refuses-a-broken-start--the-gateway-does-not-start-with-a-broken-configuration)

<!--TOC-->

## Purpose

How the program gets onto a host and how the user starts and stops its background services. The checks after the setup belong to `SPEC-doctor.md`, and the help of a coding agent belongs to `SPEC-skills.md`. The commands and the created files are in [the interface contract](./SPEC-setup/interface-contract.md).

## Requirements

### `setup:setup-makes-a-host-ready` — Setup makes a host ready

When the user runs `agents-bunker setup`, the program MUST create the missing folders, each missing writable path of the jail, and the service files, start the gateway, run the diagnosis, and print each open step.

The writable paths are the lines of `write` with no wildcard, those of the configuration, of each catalog file in use, and of each agent file whose command is on the host, except a login file of the host that an agent file names under `login.files`. Where such a path is a link to nothing, or a link to nothing stands above it, setup creates nothing there and names the link. The same holds for a path that goes through a link below a projects folder. The exit code is that of the diagnosis. An open step is one that the program cannot do itself and that the user must do before an enabled part works, such as to store the first token of a service. The output names the command for it or, for a system file, the correction.

Where `HOME` is unset or names no folder, `agents-bunker setup` stops with exit code 78, names it, and creates and changes nothing. A relative path counts as no folder. This holds for each option and each subcommand of `setup`.

#### Scenario: A first installation

- GIVEN a host with the program and a configuration that enables one service with a token source
- WHEN the user runs `agents-bunker setup` and accepts
- THEN `agents-bunker status` says that the gateway runs, and `agents-bunker service test` passes for that service

#### Scenario: A typing error in the home folder

- GIVEN `HOME` names a folder that does not exist
- WHEN the user runs `agents-bunker setup --yes`, and then `agents-bunker setup --check`
- THEN each exit code is 78, stderr names `HOME`, and the folder still does not exist

Verify: `cargo nextest run --test acceptance -E 'test(=setup::setup_makes_a_host_ready)'`

### `setup:setup-shows-its-changes-first` — Setup shows its changes first

When setup finds a change to make, the program MUST print each file and each service that it will create, and make the change only after a yes or with `--yes`. For each writable path of the jail, it says whether it creates a file or a folder.

With `--check`, the program prints the same list and each open step, changes nothing, and runs no diagnosis. The exit code is then 0, also where a change or a step waits.

#### Scenario: Look before the change

- GIVEN a host with no setup, and GitLab is enabled with `rotate = true`
- WHEN the user runs `agents-bunker setup --check`
- THEN the output lists each file, each service, and `agents-bunker setup token gitlab`, no file changed, and the exit code is 0

Verify: `cargo nextest run --test acceptance -E 'test(=setup::setup_shows_its_changes_first)'`

### `setup:setup-needs-no-root` — Setup needs no root

The program MUST make each change of the setup as the user, inside the folders of the user.

Where a system file is the cause of a problem, the program names the file, the reason, and the correction.

#### Scenario: A missing system file

- GIVEN `/etc/protocols` does not exist, and a tool of the user needs it
- WHEN the user runs `agents-bunker setup`
- THEN the output names the file and the correction, no `sudo` ran, and no file outside the home folder changed

Verify: `cargo nextest run --test acceptance -E 'test(=setup::setup_needs_no_root)'`

### `setup:never-replace-a-file` — Setup never replaces a file

If a file that setup wants to create exists with other content, then the program MUST leave it unchanged and print the difference.

#### Scenario: A service file of a configuration manager

- GIVEN another tool already generated the service file of the gateway
- WHEN the user runs `agents-bunker setup --yes`
- THEN that file is unchanged, and the service that it describes is in use

Verify: `cargo nextest run --test acceptance -E 'test(=setup::never_replace_a_file)'`

### `setup:user-decides-where-the-setup-lands` — The user decides where the setup lands

When the user passes `--print` to `agents-bunker setup`, the program MUST print the content of each file with its path and change nothing.

#### Scenario: A home folder from a configuration manager

- GIVEN the user keeps each file of the home folder in a configuration manager
- WHEN the user runs `agents-bunker setup --print --json`
- THEN stdout holds each path with its content, and the user can put both into that manager

Verify: `cargo nextest run --test acceptance -E 'test(=setup::user_decides_where_the_setup_lands)'`

### `setup:setup-refuses-in-the-jail` — Setup refuses inside the jail

If `agents-bunker setup` or one of its subcommands runs inside the jail, then the program MUST exit with 77 and tell the agent to ask the user, except with `--check` or `--print`, which change nothing. The user documentation says that an agent outside the jail of the program can run `setup`, as it can run any other command there.

#### Scenario: An agent runs the setup

- GIVEN an agent runs in the jail
- WHEN it runs `agents-bunker setup --yes`
- THEN the exit code is 77, and nothing changed

Verify: `cargo nextest run --test acceptance -E 'test(=setup::setup_refuses_in_the_jail)'`

### `setup:setup-without-a-terminal-needs-yes` — Setup without a terminal needs a flag

If a change waits for a yes and no terminal is attached, then `agents-bunker setup` and each of its subcommands MUST exit with 77 and change nothing.

Nothing waits for a yes with `--yes`, `--check`, or `--print`, or where there is nothing to change.

#### Scenario: A script forgets the flag

- GIVEN a script with no terminal, on a host that is not ready
- WHEN it runs `agents-bunker setup`
- THEN the exit code is 77, and the output names `--yes`

Verify: `cargo nextest run --test acceptance -E 'test(=setup::setup_without_a_terminal_needs_yes)'`

### `setup:second-run-changes-nothing` — A second run changes nothing

When the user runs `agents-bunker setup` on a host that is ready, the program MUST change nothing and exit with 0.

This also holds with no terminal and no flag.

#### Scenario: Run it again

- GIVEN a setup that passed
- WHEN the user runs `agents-bunker setup --yes` again
- THEN each file has the same content and time, and no service restarted

Verify: `cargo nextest run --test acceptance -E 'test(=setup::second_run_changes_nothing)'`

### `setup:encrypted-storage-warns-about-its-keys` — Encrypted storage warns about its keys

When setup finds a storage service that it did not set up before, the program MUST warn that the stored files are lost without the encryption keys, and tell the user to back them up.

The check `storage-key-backup` of `agents-bunker doctor storage` is a note. It names the backup of the keys for each service with an encrypted remote, each time that it runs. The program records nothing, so the note stays after the backup.

#### Scenario: A new storage service

- GIVEN the user added an encrypted storage service
- WHEN the user runs `agents-bunker setup`
- THEN the output holds the warning with the name of the service

#### Scenario: The note of the diagnosis

- GIVEN the setup of an encrypted storage service passed
- WHEN the user runs `agents-bunker doctor storage` two times
- THEN each output names the service and the backup of its keys, and each exit code is 0

Verify: `cargo nextest run --test acceptance -E 'test(=setup::encrypted_storage_warns_about_its_keys)'`

### `setup:status-names-each-listener` — Status names what runs

When the user runs `agents-bunker status`, the program MUST print the state and the port of each enabled service, and exit with 0 also when one of them does not listen.

The text output also names the side where the command runs. Where no service is enabled, it says that. The user documentation says that `agents-bunker status` in a session shows whether the agent runs in the jail, also where a session manager started it.

#### Scenario: One port is taken

- GIVEN another program holds the port of Jira
- WHEN the user runs `agents-bunker status --json`
- THEN the entry of Jira says `not listening`, each other entry says `listening`, and the exit code is 0

Verify: `cargo nextest run --test acceptance -E 'test(=setup::status_names_each_listener)'`

### `setup:removal-leaves-the-files-of-the-user` — A removal leaves the files of the user

When the user runs `agents-bunker setup --remove`, the program MUST stop its services and remove the files that it created, and leave the configuration, the catalog files of the user, the saves of the git safeguard, and each writable folder and file of the configuration and of the catalog files.

The folders of `session.folders` stay too, and the output names them. Each installed skill goes, except one that the user changed. The program follows no link for this, by `jail:links-stay-links`.

#### Scenario: Leave the program

- GIVEN a host with a full setup, a client folder with a file of a session, and two installed skills, one of which the user changed
- WHEN the user runs `agents-bunker setup --remove --yes`
- THEN no service of the program runs, its stored tokens and the unchanged skill are gone, the changed skill and `config.toml` are unchanged, and the client folder still holds the file and is in the output

Verify: `cargo nextest run --test acceptance -E 'test(=setup::removal_leaves_the_files_of_the_user)'`

### `setup:gateway-starts-with-the-session` — The gateway starts at login and after a crash

Where the setup is complete, the gateway MUST start at the login of the user and start again after a crash.

At each login, the program also creates the missing writable paths of the jail in the runtime folder of the user, because this folder is empty after a boot. A folder that it creates there has the mode 0700.

#### Scenario: A crash

- GIVEN the gateway runs
- WHEN its process is killed
- THEN within 10 seconds, `agents-bunker status` says that it runs

#### Scenario: A login after a boot

- GIVEN `jail.write` names a folder in the runtime folder, and the host starts again
- WHEN the user logs in and runs `agents-bunker run -- true`
- THEN the exit code is 0, and the folder exists with the mode 0700

Verify: `cargo nextest run --test acceptance -E 'test(=setup::gateway_starts_with_the_session)'`

### `setup:gateway-refuses-a-broken-start` — The gateway does not start with a broken configuration

If the configuration holds an error when the gateway starts, then the gateway MUST open no port, name the file and the line in its journal, and start when the file is valid.

#### Scenario: A login after a broken edit

- GIVEN `config.toml` has an open quote, and the user logs in
- WHEN the user corrects the file
- THEN no port was open before the correction, and each one is open within 10 seconds after it

Verify: `cargo nextest run --test acceptance -E 'test(=setup::gateway_refuses_a_broken_start)'`
