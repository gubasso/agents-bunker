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
  - [`setup:update-restarts-the-gateway` — An update starts the gateway again](#setupupdate-restarts-the-gateway--an-update-starts-the-gateway-again)
  - [`setup:uninstall-works-without-the-program` — The uninstall works without the program](#setupuninstall-works-without-the-program--the-uninstall-works-without-the-program)
  - [`setup:gateway-refuses-a-broken-start` — The gateway does not start with a broken configuration](#setupgateway-refuses-a-broken-start--the-gateway-does-not-start-with-a-broken-configuration)

<!--TOC-->

## Purpose

How the program gets onto a host and how the user starts and stops its background services. The checks after the setup belong to `SPEC-doctor.md`, and the help of a coding agent belongs to `SPEC-skills.md`. The commands and the created files are in [the interface contract](./SPEC-setup/interface-contract.md).

## Requirements

### `setup:setup-makes-a-host-ready` — Setup makes a host ready

When the user runs `agents-bunker setup`, the program MUST create the missing folders, each missing writable path of the jail, and the service files, start the gateway, run the diagnosis, and print each open step.

It also installs the two skills, by `skills:skills-land-for-the-user`, and writes the files of the update and of the uninstall. One yes covers all of it.

The writable paths are the lines of `write` with no wildcard, those of the configuration, of each catalog file in use, and of each agent file whose command is on the host, except a login file of the host that an agent file names under `login.files`. Where such a path is a link to nothing, or a link to nothing stands above it, setup creates nothing there and names the link. The same holds for a path that goes through a link below a projects folder. The exit code is that of the diagnosis. An open step is one that the program cannot do itself and that the user must do before an enabled part works, such as to store the first token of a service. The output names the command for it or, for a system file, the correction.

Where `HOME` is unset or names no folder, `agents-bunker setup` stops with exit code 78, names it, and creates and changes nothing. A relative path counts as no folder. This holds for each option and each subcommand of `setup`. `agents-bunker setup` and each of its subcommands also stop with exit code 78 in the case of `jail:links-stay-links` where the data folder or the state folder of agents-bunker is in a projects folder, before they write anything, except `--remove`, `--check`, and `--print`. The stop for `HOME` has no exception.

#### Scenario: A first installation

- GIVEN a host with the program and a configuration that enables one service with a token source
- WHEN the user runs `agents-bunker setup` and accepts
- THEN `agents-bunker status` says that the gateway runs, and `agents-bunker service test` passes for that service

#### Scenario: A wrong home folder, and a state folder in a project

- GIVEN `HOME` names a folder that does not exist
- WHEN the user runs `agents-bunker setup --yes`, and then `agents-bunker setup --check`. The user then corrects `HOME`, sets `XDG_STATE_HOME` to `~/Projects/a/.state`, which does not exist, and runs `agents-bunker setup --yes`, `agents-bunker setup skills --yes`, and `agents-bunker setup --check`
- THEN each of the first two exit codes is 78, stderr names `HOME`, and the folder still does not exist. The next two exit codes are 78 too, stderr names `XDG_STATE_HOME`, the last exit code is 0, and `~/Projects/a/.state` still does not exist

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

A file that setup wrote itself is the exception. Where its content still has the checksum in [the list of the setup](./SPEC-setup/interface-contract.md#file-formats), setup shows the change and brings the file to the content of this program after the yes. A file with no line that has exactly this content, and whose path is no link, gets its line after the yes, except where a link in a place that a session can write is on its way, by `jail:links-stay-links`. This holds for `agents-bunker setup skills` too. For each other file, the output also says that the way out is to delete the file and to run `agents-bunker setup` again.

Where the list is missing, `agents-bunker setup` writes it again. Where it is there and the program cannot read it, or a line has another form, no command replaces it. `agents-bunker setup` and `agents-bunker setup skills` then change nothing, name the list, and exit with 69, and `--check` names it as an open step. The way out is to delete this file and to run `agents-bunker setup` again. The user documentation says that a skill that the user deleted earlier comes back then.

#### Scenario: A service file of a configuration manager

- GIVEN another tool already generated the service file of the gateway
- WHEN the user runs `agents-bunker setup --yes`
- THEN that file is unchanged, and the service that it describes is in use

#### Scenario: A damaged list

- GIVEN a full setup, and the list of the setup holds a line that is no line of a list
- WHEN the user runs `agents-bunker setup --yes`, deletes the list, and runs the command again
- THEN the first exit code is 69, nothing changed, and stderr names the list and says to delete it, and after the second run, the list has a line for each file that setup wrote

Verify: `cargo nextest run --test acceptance -E 'test(=setup::never_replace_a_file)'`

### `setup:user-decides-where-the-setup-lands` — The user decides where the setup lands

When the user passes `--print` to `agents-bunker setup`, the program MUST print the content of each file with its path and change nothing. The output holds no script of the uninstall and no list of the setup, because these serve only what setup wrote itself.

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

This also holds with no terminal and no flag. A host is not ready where a file that setup wrote, and that is not changed, does not have the content of this program, or where the gateway still runs from an earlier program file. Setup then lists the change, and starts the gateway again after the yes.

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

The text output also names the side where the command runs. Where no service is enabled, it says that. Where services are enabled and the gateway does not run, whatever the cause, it says that and names `agents-bunker doctor`. `agents-bunker run` then prints the same line on stderr, and the start goes on, except where a rule stops it. The user documentation says that `agents-bunker status` in a session shows whether the agent runs in the jail, also where a session manager started it.

#### Scenario: One port is taken

- GIVEN another program holds the port of Jira
- WHEN the user runs `agents-bunker status --json`
- THEN the entry of Jira says `not listening`, each other entry says `listening`, and the exit code is 0

#### Scenario: A session without the gateway

- GIVEN a service is enabled, and the user stopped the gateway
- WHEN the user runs `agents-bunker run -- true`
- THEN stderr says that the gateway does not run and names `agents-bunker doctor`, and the exit code is 0

Verify: `cargo nextest run --test acceptance -E 'test(=setup::status_names_each_listener)'`

### `setup:removal-leaves-the-files-of-the-user` — A removal leaves the files of the user

When the user runs `agents-bunker setup --remove`, the program MUST stop its services and remove the files that it created, and leave the configuration, the catalog files of the user, and each writable folder and file of the configuration and of the catalog files.

The folders of `session.folders` stay too, and the output names them. Each installed skill goes, except a changed one, by `skills:skills-match-the-program`, and the output names each one that stays. The list of the setup and the script of the uninstall go too, the list last but one and the script last. A file of the setup whose content does not have its checksum in the list stays, and the output names it. Where files of the setup are there, and the list is missing or the program cannot read it, the program changes nothing, names the list with its way out, by `setup:never-replace-a-file`, and exits with 69. The program follows no link for this, by `jail:links-stay-links`. It stops and disables the units in the order of `setup:uninstall-works-without-the-program`.

#### Scenario: Leave the program

- GIVEN a host with a full setup, a client folder with a file of a session, and two installed skills, one of which the user changed
- WHEN the user runs `agents-bunker setup --remove --yes`
- THEN no service of the program runs, its stored tokens and the unchanged skill are gone, the changed skill and `config.toml` are unchanged, and the client folder still holds the file. The output names that folder and the changed skill

Verify: `cargo nextest run --test acceptance -E 'test(=setup::removal_leaves_the_files_of_the_user)'`

### `setup:gateway-starts-with-the-session` — The gateway starts at login and after a crash

Where the setup is complete, the gateway MUST start at the login of the user and start again after a crash.

At each login, the program also creates the missing writable paths of the jail in the runtime folder of the user, because this folder is empty after a boot. A folder that it creates there has the mode 0700.

At each stop, also at a logout or a new start, the gateway closes its ports and sockets and takes no new request, also on a connection that is still open. It finishes the open requests and its own renewals of tokens for at most 30 seconds, and then ends. It starts no new renewal. The user documentation says that a longer push breaks off then and can be repeated.

#### Scenario: A crash

- GIVEN the gateway runs
- WHEN its process is killed
- THEN within 10 seconds, `agents-bunker status` says that it runs

#### Scenario: A login after a boot

- GIVEN `jail.write` names a folder in the runtime folder, and the host starts again
- WHEN the user logs in and runs `agents-bunker run -- true`
- THEN the exit code is 0, and the folder exists with the mode 0700

#### Scenario: A stop with open requests

- GIVEN one open request needs 10 more seconds, and another one needs 60
- WHEN the service of the gateway stops
- THEN a new request finds a closed port, the first answer is complete, the second one breaks off, and the gateway ends after at most 30 seconds

Verify: `cargo nextest run --test acceptance -E 'test(=setup::gateway_starts_with_the_session)'`

### `setup:update-restarts-the-gateway` — An update starts the gateway again

When the program file changes, or a link on the way to it, the service of the gateway MUST start again with the new program.

Setup writes a path unit of systemd for this, so the gateway does not watch the file itself. A gateway that the user stopped stays stopped. Where systemd does not see the change, for example on some network folders and possibly for a link, the next login or `agents-bunker setup` does it. The user documentation says this. It also says that after an update with a new format of the configuration, the gateway opens no port until the user changed the file, by `config:migrate-prints-the-current-format`.

Where the program file is missing or cannot be executed, the service does not start and does not try again, and a gateway that runs goes on.

The service names the program by a path that stays valid after an update, also where a package manager keeps the program behind a link. This is the path of `agents-bunker` in the `PATH` where it leads to the running program, or else the path of the command that the user started. It is absolute, and no link in it is resolved. Setup prints it.

Where a session can write the program file, a link, or a folder on the way to it, setup writes no path unit, removes the one that it wrote before, and names the place. Where the user changed that unit, setup keeps it and says that it still starts the gateway. Otherwise a session could make the host start a program of its choice at once. The check `program-place` names such a place too, for example after a new line of `jail.write`, and says that `agents-bunker setup` removes the unit. The next login and a start by the user use the program file as before.

#### Scenario: An update

- GIVEN the gateway runs, and no session can write the place of the program
- WHEN an installer replaces the program file
- THEN the gateway runs from the new file, with no command of the user

#### Scenario: The program is gone

- GIVEN the user removed the program file, and the gateway stopped
- WHEN the user logs in
- THEN the service did not start, and systemd does not try it again

#### Scenario: A program in a writable folder

- GIVEN a setup that passed, and then a new line of `jail.write` that opens the folder of the program
- WHEN the user runs `agents-bunker doctor host`, and then `agents-bunker setup --yes`
- THEN the first output names the folder and `agents-bunker setup`, and after the second command, the path unit is gone, and a change of the program file starts nothing

Verify: `cargo nextest run --test acceptance -E 'test(=setup::update_restarts_the_gateway)'`

### `setup:uninstall-works-without-the-program` — The uninstall works without the program

When the user runs the script of the uninstall, the script MUST stop the service, remove what `agents-bunker setup --remove` removes, remove the program by the way in which it was installed, and remove itself, also where the program is gone.

The script first goes to the folder `/` and stays there, and starts each other program from there. It lists what goes and what stays, with the stored tokens and the program, says to end each session first, and asks once. After a no, or with no terminal, it exits with 77 and changes nothing. After the yes, it stops and disables the path unit first, then the service, and waits for the end of the gateway. A unit that is not there counts as stopped. Where the gateway does not stop, the script removes nothing and exits with 69. The user documentation also says to end each session first.

The script removes only single files: those of [the list of the setup](./SPEC-setup/interface-contract.md#file-formats) with the content of their checksum, and the plain files directly in the folder of the stored tokens. It removes a folder only when it is empty. It opens and removes nothing that is no plain file. It keeps and names a file that changed, each file of a changed skill, and a file whose path, or a folder on its way, became a link. It also names what `setup --remove` leaves. Where the list is missing or the script cannot read it, the script changes nothing and exits with 69. It then names the list with its way out, by `setup:never-replace-a-file`, and what the user can remove by hand: the files of the service and of the update, the script, the names of both skills, and the folder of the stored tokens, with the words that login tokens are in it.

For the program, the script asks cargo first, then the Nix profile of the user, and removes it with the tool that lists it. Where neither one lists it, the script removes a plain file in a folder of the user, by [the ways of the uninstall](./SPEC-setup/interface-contract.md#file-formats). In each other case, such as a system package or a build in a project, it names the path and says that the user removes the program. Where the program file is missing, the script removes no program, this step passes, and the script names each tool that still lists it. The list goes last but one, and the script last. Where a step fails, the script names it, both stay, and the exit code is 69. So a second run knows what is left.

#### Scenario: The program file is missing

- GIVEN a full setup with a stored token, an unchanged and a changed skill, a client folder with a file, and no program file any more
- WHEN the user runs the script and gives a yes
- THEN no service of the program runs, the token, the unchanged skill, the service file, and the script are gone, the changed skill, `config.toml`, and the client folder are as before, the output names each of these three, and the exit code is 0

#### Scenario: A program that cargo installed

- GIVEN cargo lists the program as its own, and another file in the same folder is not in its list
- WHEN the user runs the script from a project and gives a yes
- THEN `cargo` ran in the folder `/` and removed the program, and the other file is still there

#### Scenario: The list is gone

- GIVEN a full setup with a stored token, and the user deleted the list
- WHEN the user runs the script, then `agents-bunker setup --yes`, and then the script with a yes
- THEN the first exit code is 69, no file is gone, and the output names the list and the folder of the tokens, and after the last command, the service file, the token, the list, and the script are gone

#### Scenario: A folder became a link

- GIVEN the user moved the folder of a skill to another place and left a link to it
- WHEN the user runs the script and gives a yes
- THEN the files behind the link are as before, and the output names the skill

Verify: `cargo nextest run --test acceptance -E 'test(=setup::uninstall_works_without_the_program)'`

### `setup:gateway-refuses-a-broken-start` — The gateway does not start with a broken configuration

If the configuration holds an error when the gateway starts, then the gateway MUST open no port, name the file and the line in its journal, and start when the file is valid.

#### Scenario: A login after a broken edit

- GIVEN `config.toml` has an open quote, and the user logs in
- WHEN the user corrects the file
- THEN no port was open before the correction, and each one is open within 10 seconds after it

Verify: `cargo nextest run --test acceptance -E 'test(=setup::gateway_refuses_a_broken_start)'`
