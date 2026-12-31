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
  - [`setup:uninstall-leaves-the-files-of-the-user` — An uninstall leaves the files of the user](#setupuninstall-leaves-the-files-of-the-user--an-uninstall-leaves-the-files-of-the-user)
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

Where `HOME` is unset or names no folder, `agents-bunker setup` stops with exit code 78, names it, and creates and changes nothing. A relative path counts as no folder. This holds for each option and each subcommand of `setup`, for `agents-bunker uninstall`, and for `agents-bunker gateway run`. `agents-bunker setup` and each of its subcommands also stop with exit code 78 in the case of `jail:links-stay-links` where the data folder or the state folder of agents-bunker is in a projects folder, before they write anything, except `--check` and `--print`. The stop for `HOME` has no exception.

#### Scenario: A first installation

- GIVEN a host with the program and a configuration that enables one service with a token source
- WHEN the user runs `agents-bunker setup` and accepts
- THEN `agents-bunker status` says that the gateway runs, and `agents-bunker service test` passes for that service

#### Scenario: A wrong home folder, and a state folder in a project

- GIVEN in each test of a wrong home folder, `HOME` names a folder that does not exist, and in the test of a state folder in a project, `HOME` is right
- WHEN in one test of a wrong home folder, the user runs `agents-bunker setup --yes`, and in another one, `agents-bunker setup --check`. In the test of a state folder in a project, the user sets `XDG_STATE_HOME` to `~/Projects/a/.state`, which does not exist, and runs `agents-bunker setup --yes`, `agents-bunker setup skills --yes`, and `agents-bunker setup --check`
- THEN in each test of a wrong home folder, the exit code is 78, stderr names `HOME`, and the folder still does not exist. In the test of a state folder in a project, the first two exit codes are 78, stderr names `XDG_STATE_HOME`, the last exit code is 0, and `~/Projects/a/.state` still does not exist

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=setup::setup_makes_a_host_ready) | test(=setup::setup_with_a_wrong_home_changes_nothing) | test(=setup::each_form_of_setup_needs_a_home) | test(=setup::setup_stops_with_its_folders_in_a_project) | test(=program::state_folder_behind_a_link_to_nothing_stops_the_start)'`

### `setup:setup-shows-its-changes-first` — Setup shows its changes first

When setup finds a change to make, the program MUST print each file and each service that it will create, and make the change only after a yes or with `--yes`. For each writable path of the jail, it says whether it creates a file or a folder.

With `--check`, the program prints the same list and each open step, changes nothing, and runs no diagnosis. The exit code is then 0, also where a change or a step waits.

#### Scenario: Look before the change

- GIVEN a host with no setup, and GitLab is enabled with `rotate = true`
- WHEN the user runs `agents-bunker setup --check`
- THEN the output lists each file, each service, and `agents-bunker setup token gitlab`, no file changed, and the exit code is 0

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=setup::setup_shows_its_changes_first) | test(=setup::look_before_the_setup_shows_the_first_token)'`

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

If `agents-bunker setup`, one of its subcommands, `agents-bunker uninstall`, or a command of `agents-bunker gateway` runs inside the jail, then the program MUST exit with 77 and tell the agent to ask the user to run this command on the host, except with `--check` or `--print`, which change nothing. The user documentation says that an agent outside the jail of the program can run `setup`, as it can run any other command there.

#### Scenario: An agent runs the setup

- GIVEN an agent runs in the jail
- WHEN it runs `agents-bunker setup --yes`, and then `agents-bunker gateway restart`
- THEN each exit code is 77, stderr names that command and says to ask the user to run it on the host, and nothing changed

Verify: `cargo nextest run --test acceptance -E 'test(=setup::setup_refuses_in_the_jail)'`

### `setup:setup-without-a-terminal-needs-yes` — Setup without a terminal needs a flag

If a change waits for a yes and no terminal is attached, then `agents-bunker setup`, each of its subcommands, and `agents-bunker uninstall` MUST exit with 77 and change nothing.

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

The text output also names the side where the command runs. Where no service is enabled, it says that. On the host, where services are enabled and the gateway does not run, whatever the cause, it says that and names `agents-bunker doctor`. In a session, it leaves this out, because a session cannot know it. Where services are enabled and the gateway does not run, `agents-bunker run` prints the same line on stderr, but only where it starts a jail on the host. The start goes on, except where a rule stops it. The user documentation says that `agents-bunker status` in a session shows whether the agent runs in the jail, also where a session manager started it.

#### Scenario: One port is taken

- GIVEN another program holds the port of Jira
- WHEN the user runs `agents-bunker status --json`
- THEN the entry of Jira says `not listening`, each other entry says `listening`, and the exit code is 0

#### Scenario: A session without the gateway

- GIVEN a service is enabled, and the user stopped the gateway
- WHEN in a second test, the user runs `agents-bunker run -- true`, and then again with no enabled service
- THEN stderr of the first one says that the gateway does not run and names `agents-bunker doctor`, the second one prints no such line, and each exit code is 0

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=setup::status_names_each_listener) | test(=setup::session_starts_without_the_gateway)'`

### `setup:uninstall-leaves-the-files-of-the-user` — An uninstall leaves the files of the user

When the user runs `agents-bunker uninstall`, the program MUST stop its services, remove the stored tokens and the files that it created, and leave the configuration, the catalog files of the user, and each writable folder and file of the configuration and of the catalog files.

Without `--yes`, it names what it stops and removes, the stored tokens included, and asks. It stops and disables the path unit first, then the service, also where [the list of the setup](./SPEC-setup/interface-contract.md#file-formats) does not name them, and waits for the end of the gateway. A unit that is not there counts as stopped. Where the gateway does not stop, or another one runs, by the check of `gateway:one-local-port-per-service`, the program removes nothing, says that a gateway still runs and can write a new token, and exits with 69.

The program removes each file of the list whose content has the checksum of its line, except the script of the uninstall, and takes the line out of the list. It keeps and names each other file, also in a skill. It removes a folder of a skill that is empty after this. What stays by this rule does not change the exit code, which is 0 where each step passed, also where its files, its tokens, and its services are gone already. It removes the plain files directly in the folder of the stored tokens, and `gateway.lock` in the folder above. It follows no link in a place that a session can write, by `jail:links-stay-links`. It also keeps and names a file that is a link itself, except a unit file, where `systemctl` removes the link and not its target, and each file below a folder of a skill or a folder `agents-bunker` that is a link. Where the folder of the stored tokens or the folder `agents-bunker` above it is a link itself, or such a link is on the way, it removes no token and no `gateway.lock`, and names the folder. The program itself, the list, and the script stay. The folders of `session.folders` stay too, and the output names them. Where files of the setup are there, and the list is missing or the program cannot read it, the program changes nothing, names the list with its way out, by `setup:never-replace-a-file`, and exits with 69.

#### Scenario: Leave the program

- GIVEN a host with a full setup, a client folder with a file of a session, and two installed skills, and the user changed one file of one of them
- WHEN the user runs `agents-bunker uninstall --yes` two times, and later `agents-bunker setup --yes`
- THEN after the first command, no service of the program runs, its stored tokens, `gateway.lock`, and each unchanged file of both skills are gone, and the changed file, `config.toml`, the file of the session, the list, and the script are still there. The output names the client folder and the changed file. The second command exits with 0 and changes nothing. After `agents-bunker setup --yes`, the skill that the user did not change is there again

#### Scenario: A gateway that does not stop

- GIVEN the gateway runs, once as the service, which systemd does not stop, and once started by hand
- WHEN the user runs `agents-bunker uninstall --yes` each time
- THEN each exit code is 69, stderr says that a gateway still runs, and each file and each stored token is still there

#### Scenario: A token folder and a skill behind a link

- GIVEN the folder of the stored tokens is a link to another folder with a file, and the user moved the folder of one skill to another place and left a link to it
- WHEN the user runs `agents-bunker uninstall --yes`
- THEN that file is still there, the output names the folder, and each file behind the link of the skill is still there

Verify: `cargo nextest run --test acceptance -E 'test(=setup::uninstall_leaves_the_files_of_the_user)'`

### `setup:gateway-starts-with-the-session` — The gateway starts at login and after a crash

Where the setup is complete, the gateway MUST start at the login of the user and start again after a crash.

The service runs `agents-bunker gateway run`. The user can also start this command by hand or from an own service file, also before a setup. The user documentation says this.

After several failed starts in a short time, systemd does not try again. `agents-bunker gateway restart` then starts the gateway, and so does an update by `setup:update-restarts-the-gateway`.

At each login, the program also creates the missing writable paths of the jail in the runtime folder of the user, because this folder is empty after a boot. A folder that it creates there has the mode 0700.

At each stop, also at a logout or a new start, the gateway closes its ports and sockets and takes no new request, also on a connection that is still open. It finishes the open requests, also one that waits for the command of its secret, and its own renewals of tokens for at most 30 seconds, and then ends. For a request that it does not finish, it closes the connection and makes up no answer. It starts no new renewal. The user documentation says that a longer push breaks off then and can be repeated.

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
- THEN a new request finds a closed port, the first answer is complete, the connection of the second one ends with no made-up answer, and the gateway ends after at most 30 seconds

Verify: `cargo nextest run --test acceptance -E 'test(=setup::gateway_starts_with_the_session)'`

### `setup:update-restarts-the-gateway` — An update starts the gateway again

When the program file changes, the service of the gateway MUST start again with the new program.

Setup writes a path unit of systemd for this, so the gateway does not watch the file itself. A gateway whose service the user stopped stays stopped until the next login. Systemd does not see a link that gets a new target, such as after an update of a Nix profile, or a change on some network folders. The user then runs `agents-bunker gateway restart`, or their Nix configuration restarts the service. The command also starts a gateway that does not run. Each message that names the command that starts the gateway names this one. Where the service file is missing, it names two others in its place: `agents-bunker gateway run`, which starts the gateway in this terminal, and `agents-bunker setup`, which starts it at each login. In a session, which cannot run these commands, the message names `agents-bunker doctor` on the host in place of each of them, except in the refusal of one of these commands, by `setup:setup-refuses-in-the-jail`. The user documentation says this. It also says that after an update with a new format of the configuration, the gateway opens no port until the user changed the file, by `config:migrate-prints-the-current-format`.

Where the program file is missing or cannot be executed, a gateway that runs goes on, and a new start fails. When a working program file is there again, the path unit, where setup wrote one, starts the gateway, unless the user stopped it. The gateway never writes its own program file, because each change starts it again.

The service names the program by a path that stays valid after an update, also where a package manager keeps the program behind a link. This is the path of `agents-bunker` in the `PATH` where it leads to the running program, or else the path of the command that the user started. It is absolute, and no link in it is resolved. Setup prints it.

Where a session can write the program file, a link, or a folder on the way to it, setup writes no path unit, removes the one that it wrote before, and names the place. Where the user changed that unit, setup keeps it and says that it still starts the gateway. Otherwise a session could make the host start a program of its choice at once. The check `program-place` names such a place too, for example after a new line of `jail.write`, and says that `agents-bunker setup` removes the unit. The next login and `agents-bunker gateway restart` use the program file as before.

#### Scenario: An update

- GIVEN the gateway runs, and no session can write the place of the program
- WHEN an installer replaces the program file
- THEN the gateway runs from the new file, with no command of the user

#### Scenario: The program comes back

- GIVEN a setup that passed, no session can write the place of the program, the program file is gone, and the gateway did not start at the login
- WHEN the user installs the program at the same place
- THEN the gateway runs, with no other command of the user

#### Scenario: A gateway that the user stopped

- GIVEN the user stopped the service of the gateway, and then an installer replaced the program file
- WHEN the user runs `agents-bunker gateway restart`
- THEN the gateway did not run before the command, and it runs from the new file after it

#### Scenario: A program in a writable folder

- GIVEN a setup that passed, and then a new line of `jail.write` that opens the folder of the program
- WHEN the user runs `agents-bunker doctor host`, and then `agents-bunker setup --yes`
- THEN the first output names the folder and `agents-bunker setup`, and after the second command, the path unit is gone, and a change of the program file starts nothing

Verify: `cargo nextest run --test acceptance -E 'test(=setup::update_restarts_the_gateway)'`

### `setup:uninstall-works-without-the-program` — The uninstall works without the program

When the user runs the script of the uninstall, the script MUST run `agents-bunker uninstall --yes`, remove what the list of the setup still proves, remove the program where it finds how it was installed, and then remove the list and itself, also where the program is gone.

The script comes with the program, and setup writes it with the name of the program in it. It shows its plan and asks once. The script itself removes no file outside the home folder, also not the list or its own file, and names each one that stays. The user documentation says to end each session and each gateway that the user started first, and to start the script and `agents-bunker uninstall` with the values of the setup for the `XDG` variables, because with another `XDG_STATE_HOME`, the script finds no list and deletes nothing. It says that the yes also removes the stored tokens. Where `agents-bunker setup` names the script, it says this too. The script tries to stop each unit of the list that is there in a folder `systemd/user`, also one whose file it does not delete itself. Where `systemctl` cannot stop one, the script exits with 1 before it deletes anything itself, and the list and the script stay for a second run. Where the program is gone or its command fails, the script leaves the stored tokens and says at its end that login tokens can stay. The way out is to delete their folder by hand.

#### Scenario: The program file is missing

- GIVEN a full setup with a stored token, two installed skills, one of which has a changed file, `~/.config` as a link to another folder in the home folder, and no program file any more
- WHEN the user runs the script and gives a yes
- THEN no service of the program runs, each unchanged file of the setup, the list, and the script are gone, the token, the changed file, and `config.toml` are as before, and the exit code is 0

Verify: `cargo nextest run --test acceptance -E 'test(=setup::uninstall_works_without_the_program)'`

### `setup:gateway-refuses-a-broken-start` — The gateway does not start with a broken configuration

If the configuration holds an error when the gateway starts, then the gateway MUST open no port, name the file and the line in its log, and start when the file is valid.

#### Scenario: A login after a broken edit

- GIVEN `config.toml` has an open quote, and the user logs in
- WHEN the user corrects the file
- THEN no port was open before the correction, and each one is open within 10 seconds after it

Verify: `cargo nextest run --test acceptance -E 'test(=setup::gateway_refuses_a_broken_start)'`
