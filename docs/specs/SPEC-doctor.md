# Doctor Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`doctor:check-names-its-next-step` — Each check has a name, a kind, and a next step](#doctorcheck-names-its-next-step--each-check-has-a-name-a-kind-and-a-next-step)
  - [`doctor:doctor-changes-nothing` — Doctor changes nothing](#doctordoctor-changes-nothing--doctor-changes-nothing)
  - [`doctor:category-runs-alone` — One category runs alone](#doctorcategory-runs-alone--one-category-runs-alone)
  - [`doctor:exit-code-follows-the-result` — The exit code follows the result](#doctorexit-code-follows-the-result--the-exit-code-follows-the-result)
  - [`doctor:side-is-found-by-itself` — Doctor finds its side by itself](#doctorside-is-found-by-itself--doctor-finds-its-side-by-itself)
  - [`doctor:only-enabled-parts-are-checked` — Only the enabled parts are checked](#doctoronly-enabled-parts-are-checked--only-the-enabled-parts-are-checked)
  - [`doctor:host-can-start-the-jail` — The host can start the jail](#doctorhost-can-start-the-jail--the-host-can-start-the-jail)
  - [`doctor:write-patterns-are-counted` — Each pattern shows its count](#doctorwrite-patterns-are-counted--each-pattern-shows-its-count)
  - [`doctor:jail-shows-no-secret` — The jail shows no known secret and no known host socket](#doctorjail-shows-no-secret--the-jail-shows-no-known-secret-and-no-known-host-socket)
  - [`doctor:desktop-refuses-the-jail` — The desktop refuses the jail](#doctordesktop-refuses-the-jail--the-desktop-refuses-the-jail)
  - [`doctor:permissions-behave-as-configured` — Each permission behaves as configured](#doctorpermissions-behave-as-configured--each-permission-behaves-as-configured)
  - [`doctor:config-shows-the-context` — Doctor config shows what is in use](#doctorconfig-shows-the-context--doctor-config-shows-what-is-in-use)
  - [`doctor:config-check-survives-a-broken-file` — The configuration check survives a broken file](#doctorconfig-check-survives-a-broken-file--the-configuration-check-survives-a-broken-file)
  - [`doctor:secret-names-in-projects-warn` — A secret file in a project warns](#doctorsecret-names-in-projects-warn--a-secret-file-in-a-project-warns)
  - [`doctor:protocols-file-is-checked` — A missing protocols file is reported](#doctorprotocols-file-is-checked--a-missing-protocols-file-is-reported)
  - [`doctor:trusted-nix-user-warns` — A trusted user of Nix is reported](#doctortrusted-nix-user-warns--a-trusted-user-of-nix-is-reported)

<!--TOC-->

## Purpose

The diagnosis: which conditions the program checks, how it reports them, and which of them it checks on each side of the jail. The list of checks, the categories, and the machine output are in [the interface contract](./SPEC-doctor/interface-contract.md).

## Requirements

### `doctor:check-names-its-next-step` — Each check has a name, a kind, and a next step

When the user runs `agents-bunker doctor`, the program MUST print each check with its id, its result, and, for a check that does not pass, the next step.

A hard check that fails means that a session or a service does not work, loses a function, or is not protected. A soft check warns.

#### Scenario: The gateway is stopped

- GIVEN a service is enabled, the gateway does not run, and its service file is missing
- WHEN the user runs `agents-bunker doctor`. In the test of `doctor network`, the user only runs `agents-bunker doctor network`, again while the gateway runs, and again with no enabled service
- THEN the line of `gateway-running` says `fail`, and names `agents-bunker gateway run` and `agents-bunker setup`. In the test of `doctor network`, the first exit code is 78, the line of `gateway-running` says `fail` and names `agents-bunker gateway run`, and nothing in the home folder changed. In the second run, this line says `pass`, and in the third one, no line names this check

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=doctor::check_names_its_next_step) | test(=doctor::gateway_check_follows_the_gateway)'`

### `doctor:doctor-changes-nothing` — Doctor changes nothing

The program MUST leave each file, each service, and each setting unchanged when it runs a check.

#### Scenario: A folder with a wrong mode

- GIVEN the token folder has the mode 0755
- WHEN the user runs `agents-bunker doctor tokens`
- THEN the output names the command that corrects it, and the mode is still 0755

Verify: `cargo nextest run --test acceptance -E 'test(=doctor::doctor_changes_nothing)'`

### `doctor:category-runs-alone` — One category runs alone

When the user runs `agents-bunker doctor <category>`, the program MUST run the checks of that category only, and also `config-valid` while the configuration holds an error.

#### Scenario: Only the configuration

- GIVEN the gateway is stopped, and the configuration is valid
- WHEN the user runs `agents-bunker doctor config`
- THEN the exit code is 0, and no line names the gateway

Verify: `cargo nextest run --test acceptance -E 'test(=doctor::category_runs_alone)'`

### `doctor:exit-code-follows-the-result` — The exit code follows the result

When the checks end, `agents-bunker doctor` MUST exit with 78 when a hard check failed, with 1 when a soft check warned and the user passed `--strict`, and with 0 in each other case.

#### Scenario: A warning in a script

- GIVEN one soft check warns, and each hard check passes
- WHEN a script runs `agents-bunker doctor`, and then `agents-bunker doctor --strict`
- THEN the exit codes are 0 and 1

Verify: `cargo nextest run --test acceptance -E 'test(=doctor::exit_code_follows_the_result)'`

### `doctor:side-is-found-by-itself` — Doctor finds its side by itself

The program MUST run the checks of the jail when it is inside the jail, by `jail:two-marks-prove-the-jail`, and the checks of the host in each other case, unless `--scope` names the side.

#### Scenario: The sandbox of another tool

- GIVEN a shell in the sandbox of another tool on the host
- WHEN it runs `agents-bunker doctor`
- THEN the output says `host`

Verify: `cargo nextest run --test acceptance -E 'test(=doctor::side_is_found_by_itself)'`

### `doctor:only-enabled-parts-are-checked` — Only the enabled parts are checked

The program MUST run the checks of a service, a storage service, or a tool only when the configuration uses it, and those of an agent only when the configuration lists it or its command is on the host.

The checks of the gateway and of its local addresses run only when at least one service is enabled.

#### Scenario: No storage

- GIVEN no storage service is enabled, and rclone is not on the host
- WHEN the user runs `agents-bunker doctor`
- THEN no line names rclone or storage

Verify: `cargo nextest run --test acceptance -E 'test(=doctor::only_enabled_parts_are_checked)'`

### `doctor:host-can-start-the-jail` — The host can start the jail

While it checks the host, the program MUST prove with a real start that the jail works, and that the kernel refuses terminal injection. Where the kernel refuses user namespaces, `jail-starts` names each kernel setting that refuses them, its value, and the value to set.

Where the start fails, `jail-starts` prints the first line of the error of `bwrap`, except where `see` cannot start: it then names the cause and `manage`, by `jail:network-and-processes-are-shared`. It also fails where `jail:links-stay-links` stops each session because of the data folder or the state folder of agents-bunker, and prints that message. Where the kernel has no setting against terminal injection, as before Linux 6.2, `terminal-injection` fails too, and the next step is a newer kernel.

#### Scenario: A kernel that allows terminal injection

- GIVEN the kernel lets a program write input into its own terminal
- WHEN the user runs `agents-bunker doctor jail`
- THEN the check `terminal-injection` fails and names the kernel setting to change

#### Scenario: A data folder in a project

- GIVEN `XDG_DATA_HOME` is `~/Projects/a/.data`, and `~/Projects/a` is a repository
- WHEN the user runs `agents-bunker doctor jail`
- THEN the check `jail-starts` fails, and its message names the variable, its value, and both ways out

Verify: `cargo nextest run --test acceptance -E 'test(=doctor::host_can_start_the_jail)'`

### `doctor:write-patterns-are-counted` — Each pattern shows its count

While it checks the host, the program MUST print each line of `jail.show` and `jail.write` that has a wildcard, starts with `!`, or opens a projects folder itself or a path inside it, with the number of paths that it matches, and warn about one that matches nothing.

It prints nothing for a line with no wildcard that opens a folder above the projects, such as `~/`. The number of a line leaves out what a later line takes back. For a line of `jail.write` that opens, a path in the projects that it does not open by `write-set:patterns-open-more-folders` is no match, so `~/**/*.ws/` counts no folder there. For a line of `jail.show` that opens, a path behind a link below a projects folder is no match either, by `jail:links-stay-links`. For a `!` line, the number is that of the existing paths that it closes, also where no earlier line opened them. For a line with no start, the output also names each folder where it acts.

#### Scenario: A renamed folder

- GIVEN `jail.write` holds `~/work/`, `~/**/*.ws/`, and `~/Projects/old.ws/`, which does not exist. The only folder with a name in `.ws` is `~/Projects/a.ws`, `jail.show` holds `!*.key`, and a tool file in use opens `~/.tool/`
- WHEN the user runs `agents-bunker doctor jail`
- THEN the output for each of the last two lines of `jail.write` says 0 and warns, and that for `!*.key` names `~/Projects` and `~/work`

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=doctor::write_patterns_are_counted) | test(=doctor::lines_of_both_lists_are_counted)'`

### `doctor:jail-shows-no-secret` — The jail shows no known secret and no known host socket

While it checks the jail, the program MUST fail when a path or a socket of the catalog file `checks/credentials` exists, except a login that `agents:needed-login-is-an-accepted-risk` names and a file that `session_files` puts there.

The user can add to it with `doctor.credential_paths` and `doctor.socket_paths`. The user documentation says that the list holds only default paths of common tools, and that a folder of the user, such as one with the secrets of projects, goes into `doctor.credential_paths`.

A socket counts only where its rights let the user connect to it, and the check opens no connection. The message names the way out, which is a `!` line of `jail.show` for the folder of the socket, or for the socket itself where the folder must stay visible. A socket that its program makes again then shows until the next start.

#### Scenario: A list that opens too much

- GIVEN `jail.show` holds `~/.config/`, which holds the login of a tool
- WHEN an agent runs `agents-bunker doctor jail` in the jail
- THEN the check `no-credentials` fails and names the path

#### Scenario: The login of a cloud tool and a folder of the user

- GIVEN `jail.show` holds `~/.aws/` with a login in it and `~/.config/foo-secrets/`, and `doctor.credential_paths` holds the second one
- WHEN an agent runs `agents-bunker doctor jail` in the jail
- THEN the check `no-credentials` fails and names both

#### Scenario: Two sockets in a system folder

- GIVEN `doctor.socket_paths` holds two sockets in two folders below `/var/tmp`, and the rights let the user connect only to the first one
- WHEN an agent runs `agents-bunker doctor jail` in the jail
- THEN the check `no-host-sockets` fails, names only the first one, and names the `!` line for its folder

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=doctor::jail_shows_no_secret) | test(=doctor::socket_counts_where_the_user_can_connect)'`

### `doctor:desktop-refuses-the-jail` — The desktop refuses the jail

While it checks the jail, the program MUST fail when an X server that the jail can reach accepts a client with no permission.

The correction names `xhost -` and `xhost -si:localuser:<user>`, because the first one does not remove the second rule, and the server option `-nolisten local`, which closes the abstract socket.

#### Scenario: An open X server

- GIVEN the user ran `xhost +` on the host, and the X server also listens on TCP
- WHEN an agent runs `agents-bunker doctor jail` in the jail
- THEN the check `desktop-closed` fails and names both commands

Verify: `cargo nextest run --test acceptance -E 'test(=doctor::desktop_refuses_the_jail)'`

### `doctor:permissions-behave-as-configured` — Each permission behaves as configured

While it checks the network from the jail, the program MUST prove that each enabled service answers, and that the gateway refuses each action that the configuration refuses.

The check asks the probe of the gateway and names each project in the path, so no request reaches the service.

#### Scenario: A push that passes by mistake

- GIVEN `push` is refused for GitHub, and the gateway runs with another configuration that allows it
- WHEN an agent runs `agents-bunker doctor network`
- THEN the check `permissions-match` fails and names `push`

Verify: `cargo nextest run --test acceptance -E 'test(=doctor::permissions_behave_as_configured)'`

### `doctor:config-shows-the-context` — Doctor config shows what is in use

When the user runs `agents-bunker doctor config`, the program MUST print the context, the values in use, each problem by `doctor:config-check-survives-a-broken-file`, and each permission that is more open than its default.

The check `project-tables` runs on the host only. It names each table `projects."<folder>"` that has no effect because of a link in its name, by `config:context-comes-from-the-folder`, and warns. It says to write the real path of the project in place of the name, for example the output of `realpath .` in its main checkout, and to make sure that it is the right project, because a session can change a link. It also names tables that have no effect because they name the same folder, and says to join them into one. While the configuration holds an error, the check does not run, and on the host, `skipped[]` names it.

Each value prints as a line of `config list`. While the configuration holds an error, the output holds only what `doctor:config-check-survives-a-broken-file` names.

#### Scenario: An open push

- GIVEN the user allowed `push` for `acme/foo`
- WHEN the user runs `agents-bunker doctor config --project acme/foo`
- THEN the output lists `push` as opened, with its file and line, and the exit code is 0

#### Scenario: A table that has no effect

- GIVEN `~/work` is a link to `/data/projects`, `jail.projects` is `["/data/projects"]`, and the configuration holds `projects."~/work/foo".env`
- WHEN the user runs `agents-bunker doctor config`, and then again with `~/work` in `jail.projects` too and with `projects."/data/projects/foo".env`
- THEN `project-tables` warns, and its text names `~/work/foo` and `realpath`, and the exit code is 0. The second time, it names both tables and says to join them, the exit code is 0, and no session in `foo` has a variable of either one

Verify: `cargo nextest run --test acceptance -E 'test(=doctor::config_shows_the_context)'`

### `doctor:config-check-survives-a-broken-file` — The configuration check survives a broken file

If the configuration holds errors, then `agents-bunker doctor config` MUST print each error with its file, its line, and its next step, except those that this rule lets it leave out, and exit with 78.

While a file does not parse, a key is unknown, a value has a wrong type, a catalog file is broken, or a name has no catalog file, such as an unknown tool, the command can leave out the checks that concern several keys. While a file misses a key or has an unknown one, the command can also leave out the checks of the values in that file. Each run that leaves out such a check, or that finds a file that does not parse or a name with no catalog file, says so in one line, for example "Correct these first, then run `agents-bunker doctor config` again: more checks follow." With `--json`, `problems_complete` is then `false`. The exit code stays 78. The command names no other error of a file that does not parse. It also names the configuration file, which is `config.toml` or the file of `AGENTS_BUNKER_CONFIG_FILE`, and each catalog file with an error. It prints no value and no default, and says that the values show after the correction. While the configuration holds an error, `agents-bunker doctor` runs only the checks that the [interface contract](./SPEC-doctor/interface-contract.md#checks) lists for this case, and names each check that it left out.

#### Scenario: Three errors

- GIVEN `config.toml` holds three unknown keys
- WHEN the user runs `agents-bunker doctor config`
- THEN the output names all three and `config.toml`, holds no line of a setting, and says that the values show after the correction

#### Scenario: More checks follow

- GIVEN `config.toml` holds an unknown key, and two enabled services with the same port
- WHEN the user runs `agents-bunker doctor config`, and then the same command with `--json`
- THEN both exit codes are 78 and both outputs name the unknown key. Each output also names the port, or the first one says that more checks follow and `problems_complete` in the second one is `false`

#### Scenario: A tool with no file

- GIVEN `config.toml` names the tool `foo`, and no catalog file has this name
- WHEN the user runs `agents-bunker doctor config --json`
- THEN the exit code is 78, `settings` is empty, `problems` names `foo`, and `problems_complete` is `false`

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=doctor::config_check_survives_a_broken_file) | test(=doctor::config_check_names_each_file_and_what_follows)'`

### `doctor:secret-names-in-projects-warn` — A secret file in a project warns

While it checks the secrets on the host, the program MUST warn about each file in a projects folder whose name matches `doctor.secret_names` and that a session with no agent file, except those under `agents`, can read. The lists decide this, so a file that only a `!` line of another agent file hides still warns, and a login file that an agent file hides in each session does not. Where the file is a link to a file that such a session can read, the warning shows a `!` line with the real path of that file.

#### Scenario: A local environment file

- GIVEN `~/Projects/foo/.env.local` exists
- WHEN the user runs `agents-bunker doctor secrets`, adds the line that it shows, and runs it again
- THEN a warning names the file, says that an agent can read it, and shows the line `!.env.local` for `jail.show`. The second time, no warning names the file

Verify: `cargo nextest run --test acceptance -E 'test(=doctor::secret_names_in_projects_warn)'`

### `doctor:protocols-file-is-checked` — A missing protocols file is reported

If `/etc/protocols` is missing on the host, then the program MUST warn, say that programs built with Nix can fail to open a network connection without it, and name the correction.

#### Scenario: A host that keeps it in another folder

- GIVEN the host has only `/usr/etc/protocols`
- WHEN the user runs `agents-bunker doctor host`
- THEN the check `protocols-file` warns, its text holds the word `Nix`, and it names a copy to `/etc/protocols` as the correction

Verify: `cargo nextest run --test acceptance -E 'test(=doctor::protocols_file_is_checked)'`

### `doctor:trusted-nix-user-warns` — A trusted user of Nix is reported

If the Nix daemon of the host says that it trusts the user, then the program MUST warn, say that each session is as good as root there, and name the way out, which is to take the user out of `trusted-users`, also a group of the user there.

In each other case, such as no `nix`, an error, no answer in 5 seconds, or no clear answer, the check passes. The user documentation says that a pass is no proof, and names the sentence of the Nix manual on `trusted-users`.

#### Scenario: A clear yes and no Nix

- GIVEN the command `nix` answers that the daemon trusts the user, and writes its current folder to a file
- WHEN the user runs `agents-bunker doctor host`, and then again with no `nix` on the host
- THEN the check `nix-trusted-user` warns and names `trusted-users`, and then it passes. The folder in the file is `/`

Verify: `cargo nextest run --test acceptance -E 'test(=doctor::trusted_nix_user_warns)'`
