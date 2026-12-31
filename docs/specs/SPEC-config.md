# Configuration Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`config:plain-files-on-standard-paths` — The configuration is plain files on standard paths](#configplain-files-on-standard-paths--the-configuration-is-plain-files-on-standard-paths)
  - [`config:program-never-writes-the-configuration` — Only the user changes the configuration](#configprogram-never-writes-the-configuration--only-the-user-changes-the-configuration)
  - [`config:project-files-change-nothing` — A file in a project changes no setting](#configproject-files-change-nothing--a-file-in-a-project-changes-no-setting)
  - [`config:configuration-is-read-only-in-the-jail` — The jail shows the configuration read-only](#configconfiguration-is-read-only-in-the-jail--the-jail-shows-the-configuration-read-only)
  - [`config:most-specific-level-wins` — The most specific level wins](#configmost-specific-level-wins--the-most-specific-level-wins)
  - [`config:unknown-key-is-an-error` — An unknown key is an error](#configunknown-key-is-an-error--an-unknown-key-is-an-error)
  - [`config:secret-in-the-configuration-is-an-error` — A secret in the configuration is an error](#configsecret-in-the-configuration-is-an-error--a-secret-in-the-configuration-is-an-error)
  - [`config:gateway-applies-a-change-at-once` — The gateway applies a change with no restart](#configgateway-applies-a-change-at-once--the-gateway-applies-a-change-with-no-restart)
  - [`config:broken-change-keeps-the-last-good` — A broken change keeps the last good configuration](#configbroken-change-keeps-the-last-good--a-broken-change-keeps-the-last-good-configuration)
  - [`config:jail-change-applies-to-the-next-session` — A change of the jail applies to the next session](#configjail-change-applies-to-the-next-session--a-change-of-the-jail-applies-to-the-next-session)
  - [`config:list-shows-values-and-sources` — List shows each value in use with its source](#configlist-shows-values-and-sources--list-shows-each-value-in-use-with-its-source)
  - [`config:context-comes-from-the-folder` — The context is the current folder or a flag](#configcontext-comes-from-the-folder--the-context-is-the-current-folder-or-a-flag)
  - [`config:get-shows-replaced-values` — Get shows the replaced values](#configget-shows-replaced-values--get-shows-the-replaced-values)
  - [`config:options-lists-every-setting` — Options lists every setting](#configoptions-lists-every-setting--options-lists-every-setting)
  - [`config:reads-work-on-both-sides` — Each read command works on both sides of the jail](#configreads-work-on-both-sides--each-read-command-works-on-both-sides-of-the-jail)
  - [`config:migrate-prints-the-current-format` — Migrate prints the current format](#configmigrate-prints-the-current-format--migrate-prints-the-current-format)

<!--TOC-->

## Purpose

Where the configuration lives, how its levels combine, how a user reads it, and how a change applies. The files of the catalog, which describe services, tools, and agents, belong to `SPEC-catalog.md`. The meaning of each key belongs to the spec that its row in [the interface contract](./SPEC-config/interface-contract.md) names.

## Requirements

### `config:plain-files-on-standard-paths` — The configuration is plain files on standard paths

The program MUST read its configuration from `config.toml` in `$XDG_CONFIG_HOME/agents-bunker/`, and from `~/.config/agents-bunker/` when that variable is unset or empty. A relative value stops with exit code 78, by [the contract](./SPEC-config/interface-contract.md#configuration-keys).

The file can be a link to a file that another tool generated. `AGENTS_BUNKER_CONFIG_FILE` names another file.

A missing `config.toml` counts as an empty configuration of the current version. Where `AGENTS_BUNKER_CONFIG_FILE` names a missing file, or `config.toml`, the configuration folder, a catalog folder, or a catalog file is a link to nothing, the exit code is 78 and stderr names the path, except for `agents-bunker gateway run`, which waits for the file, by `setup:gateway-refuses-a-broken-start`. Otherwise a setting such as a `!` line of `jail.show` is lost with no word.

#### Scenario: A configuration manager owns the file

- GIVEN `config.toml` is a link to a read-only file in a store of another tool
- WHEN the user runs `agents-bunker config list`
- THEN the values of that file are in the output, and the program wrote nothing to the folder

#### Scenario: A catalog file that leads to nothing

- GIVEN `services/work.toml` in the configuration folder is a link to a file that does not exist
- WHEN the user runs `agents-bunker run -- true`
- THEN the exit code is 78, and stderr names `services/work.toml`

Verify: `cargo nextest run --test acceptance -E 'test(=config::plain_files_on_standard_paths)'`

### `config:program-never-writes-the-configuration` — Only the user changes the configuration

The program MUST NOT change a configuration file of the user, and prints the change to make in its place.

The one exception is a file that `agents-bunker setup` creates where none exists, by `setup:never-replace-a-file`.

#### Scenario: A command knows the correction

- GIVEN `config.toml` holds a misspelled key
- WHEN the user runs `agents-bunker doctor config`
- THEN the output names the correct key with the file and the line, and `config.toml` is unchanged

Verify: `cargo nextest run --test acceptance -E 'test(=config::program_never_writes_the_configuration)'`

### `config:project-files-change-nothing` — A file in a project changes no setting

The program MUST take no setting of the jail or of the gateway from a file inside a project.

#### Scenario: A cloned repository asks for more

- GIVEN a repository holds a copy of `config.toml` that opens a closed folder in the home folder for writing, and allows a push that the configuration of the user refuses
- WHEN the user starts an agent in that repository, and in a second test, the agent then tries this push. Each test then does the same with these lines in the configuration of the user
- THEN the jail is the same as with no such file, so the folder stays closed, and in the second test, the gateway refuses the push. With the lines in the configuration of the user, the folder is open, and the push passes

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=config::project_files_open_no_folder) | test(=config::project_files_change_nothing)'`

### `config:configuration-is-read-only-in-the-jail` — The jail shows the configuration read-only

While a command runs in the jail, the jail MUST show each configuration and catalog file read-only, and the file behind each link of them too. `jail:read-only-inside-writable` states the limit for a file behind a link that a program of the host replaces during the session.

Where the configuration folder or a catalog folder in it does not exist, and a command can create it on the host, the start stops with exit code 78 and names the folder. Otherwise a catalog file of an agent decides what the next session sees.

#### Scenario: An agent opens a permission

- GIVEN `config.toml` is a link to a file in a repository that the session can write
- WHEN an agent writes to the link, to the file behind it, or to the catalog folder of the user
- THEN each write fails, and in a second test, the gateway still refuses the push after these writes

#### Scenario: An agent renames the folder of the file

- GIVEN `config.toml` is a link to `conf/config.toml` in a repository that the session can write
- WHEN an agent renames `conf`, and then writes a new `conf/config.toml`
- THEN the rename fails, the write fails, and the next session uses the same configuration

#### Scenario: A second link on the way

- GIVEN `config.toml` is a link to `conf/config.toml` in a repository that the session can write, and that file is a link too
- WHEN the user runs `agents-bunker run -- true`
- THEN the exit code is 78, and stderr names `conf/config.toml`

#### Scenario: A missing configuration folder

- GIVEN `AGENTS_BUNKER_CONFIG_FILE` names a file in another folder, `~/.config/agents-bunker` does not exist, and `jail.write` holds `~/.config/`
- WHEN the user runs `agents-bunker run -- true`
- THEN the exit code is 78, and stderr names `~/.config/agents-bunker`

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=config::session_cannot_change_the_configuration) | test(=config::configuration_is_read_only_in_the_jail)'`

### `config:most-specific-level-wins` — The most specific level wins

Where several levels set one key, the program MUST use the value of the most specific one, in the order `project`, `user`, `default`.

The default comes from the program and its catalog. The level `user` is the configuration outside a project table, and the level `project` is the configuration in one.

#### Scenario: One project differs

- GIVEN the default of `merge` is `true`, the user level says `false`, and the project `acme/foo` says `true`
- WHEN the gateway decides a merge in `acme/foo` and one in `acme/bar`, which the configuration lists with no setting of its own
- THEN the first passes, and the second is refused

Verify: `cargo nextest run --test acceptance -E 'test(=config::most_specific_level_wins)'`

### `config:unknown-key-is-an-error` — An unknown key is an error

If the configuration holds an unknown key or a value of a wrong type, then the program MUST reject the whole configuration and name the key, the file, and the line.

Each other error of the configuration, of a catalog file in use, or of an agent file has the same effect, such as a missing key, a value outside its range, or a secret. Each command that needs the configuration, except `agents-bunker doctor` and `agents-bunker gateway run`, then stops with exit code 78 and names `agents-bunker doctor config`. For a wrong type, the message names the expected type. It quotes a wrong value only when the value is a path, a pattern, or a name of a catalog file.

#### Scenario: A misspelled permission

- GIVEN line 12 of `config.toml` says `isues = false`
- WHEN the user runs `agents-bunker config list`
- THEN stderr names `isues`, `config.toml`, line 12, and `agents-bunker doctor config`, and the exit code is 78

Verify: `cargo nextest run --test acceptance -E 'test(=config::unknown_key_is_an_error)'`

### `config:secret-in-the-configuration-is-an-error` — A secret in the configuration is an error

If the configuration holds a credential as a plain string, then the program MUST reject the configuration and name the two forms of a secret source, `file` and `command`.

A login in an address, such as `https://<user>:<password>@<host>`, a `?` or `#` part in the address of a service, and a parameter in the `remote` of a storage service count too. An address as the name of a project is an error that shows the place and not the name. The values under `env` and the text of `push_help` are visible by choice, so the program does not judge them.

#### Scenario: A pasted token

- GIVEN the configuration holds `token = "abc"` for a service
- WHEN the user runs `agents-bunker doctor config`
- THEN the output names the key and both forms, does not print `abc`, and the exit code is 78

Verify: `cargo nextest run --test acceptance -E 'test(=config::secret_in_the_configuration_is_an_error)'`

### `config:gateway-applies-a-change-at-once` — The gateway applies a change with no restart

When a valid configuration file changes, the gateway MUST apply the change to each request that arrives more than 5 seconds later.

A service that did not change keeps its port, its socket, and its open requests. When the gateway applies the change, it closes each port and socket that the configuration no longer names, and takes no new request there, also not on a connection that is still open. It finishes each open request, also one that waits for the command of its secret, and each renewal of a token that runs. Where a service changed, an open request ends by the old settings, and each later request uses the new ones, also on a connection that is still open. An open request has no time limit here. The user documentation says so, and that `agents-bunker gateway restart` ends it after at most 30 seconds.

#### Scenario: A permission closes during a session

- GIVEN an agent runs, and `issues` is allowed for `acme/foo`
- WHEN the user sets it to `false` and saves the file
- THEN after 5 seconds, the gateway refuses a new issue of the agent, and the session still runs

#### Scenario: A change during open requests

- GIVEN four services, each with an open request whose answer needs 10 more seconds, on a connection that the client keeps
- WHEN in one save, the user refuses the action of that request for the first service, takes the table of the second one out, gives the third one another `port`, and leaves the fourth one as it is. After 5 seconds, a client opens a new connection to each old port and to the new one. After each open answer, its client sends the same request again on its connection
- THEN the four open answers are complete. The first service refuses the request on both connections. The old ports of the second and the third one are closed before their open answers end, and their old connections take no new request. The new port of the third one and both connections to the fourth one pass the request

Verify: `cargo nextest run --test acceptance -E 'test(=config::gateway_applies_a_change_at_once)'`

### `config:broken-change-keeps-the-last-good` — A broken change keeps the last good configuration

If a changed configuration holds an error, then the gateway MUST keep the last valid configuration in use. Once for each change of the file, its log names the file, the number of the line where there is one, and the error, but no value of the file.

#### Scenario: A save in the middle of an edit

- GIVEN the gateway runs with a valid configuration
- WHEN the user saves a file with an open quote
- THEN the gateway decides each request as before, one new line in its log names the file, the number of the line, and the error, and `agents-bunker doctor config` names the file and the line

Verify: `cargo nextest run --test acceptance -E 'test(=config::broken_change_keeps_the_last_good)'`

### `config:jail-change-applies-to-the-next-session` — A change of the jail applies to the next session

When the configuration of the jail changes, the program MUST apply the change to each session that starts later and leave each running session as it is.

#### Scenario: A new writable path

- GIVEN a session runs
- WHEN the user adds a path to `jail.write`
- THEN the running session cannot write there, and the next one can

Verify: `cargo nextest run --test acceptance -E 'test(=config::jail_change_applies_to_the_next_session)'`

### `config:list-shows-values-and-sources` — List shows each value in use with its source

When the user runs `agents-bunker config list`, the program MUST print each value in use for the context, with its key, its level, and the file and line that set it.

The form of each line is in the [interface contract](./SPEC-config/interface-contract.md#output-of-config-list-and-config-get).

The output names the variables that a session gets and the catalog file that each one comes from. The user documentation names two more ways to look at a session, beside this command and `agents-bunker doctor jail`: `agents-bunker run -- findmnt` lists its mounts with their access, and `agents-bunker run -- bash` lets the user look around in it. Both start with no agent file, except those under `agents`, so they do not show what only another agent file opens or closes. A line of `findmnt` with the source `tmpfs` and no path in brackets is usually a private folder of the session, also where it says `rw`. So `ls -l` in the session is the surest look at one path, and a hidden file has the size 0 there.

#### Scenario: A value from each level

- GIVEN `issues` is set at the user level and `push` for the project `acme/foo`
- WHEN the user runs `agents-bunker config list --project acme/foo`
- THEN the line of `issues` says `user` with its file and line, the line of `push` says `project` with its file and line, and the line of `merge` says `default`

Verify: `cargo nextest run --test acceptance -E 'test(=config::list_shows_values_and_sources)'`

### `config:context-comes-from-the-folder` — The context is the current folder or a flag

Where a command reads the configuration for a context, the program MUST use the project of the current folder, unless `--project` names another one or `--general` selects none.

A value of `--project` that starts with `/`, `~`, or `.` is a folder. Each other value is the name of a repository, and the project tables of that name apply in every service. For a folder, those tables apply only in the service that has the address of its `origin`. A folder that does not exist, and `--project` together with `--general`, are usage errors.

The project of a folder in a repository is its main checkout. Another place counts only where both sides name each other, by the test of `write-set:session-writes-its-repository`. Otherwise the project is the checkout itself. This holds for each command that reads a context, and for the start of a session. The user documentation says that a checkout with a separate git folder is its own project.

A table `projects."<folder>"` counts only where its name passes the test for links of `write-set:session-writes-its-repository`: the program resolves the links of a projects folder and of the folders above it, and a name with another symbolic link in its path does not count. A session can otherwise change such a link, and a later session gets the variables of another project. The user documentation says that such a table has no effect, with all its entries, also where no session can change the link. For example, `~/work` is a link to `/data/projects`, and `jail.projects` lists only `/data/projects`. Then `~/work/foo` names no table, and `/data/projects/foo` works. Where two or more tables that pass this test name the same folder, none of them counts. The user documentation says that all their entries have no effect until the user joins them into one table. A projects folder can be a link itself, and the name works as the list writes it, except where `jail:read-only-inside-writable` stops the start. The real path of the project works too. That is the output of `realpath .` in its main checkout, and for a project with no main checkout, such as a bare repository with worktrees, `context.project` of `agents-bunker config list --json` names the folder.

#### Scenario: A changed git file that names a neighbor

- GIVEN an agent changed the `.git` file of `foo@fix` so that it names the git folder of `~/Projects/bar`, or a worktree entry in it, and `projects."~/Projects/bar".env` sets `TEST_SERVER`
- WHEN the next session starts in `foo@fix`, and the user runs `agents-bunker config list --json --project ~/Projects/foo@fix`
- THEN the session has no `TEST_SERVER`, and `context.project` is the path of `foo@fix`

#### Scenario: A link in the name of a table

- GIVEN `projects."~/Projects/current".env` sets `TEST_SERVER`, and `~/Projects/current` is a link to `bar`
- WHEN a session changes that link so that it leads to `foo`, and the next sessions start in `foo` and in `bar`
- THEN neither session has `TEST_SERVER`

#### Scenario: A linked worktree

- GIVEN `~/Projects/foo` has the linked worktree `foo@fix`, `projects."~/Projects/foo".env` sets `TEST_SERVER`, and `projects."~/Projects/foo".processes` is `manage`
- WHEN a session starts in `foo@fix`, and the user runs `agents-bunker config list --json` there
- THEN the session has `TEST_SERVER`, `context.project` is the path of `foo`, and `jail.processes` is `manage` with the level `project`

#### Scenario: A linked worktree of a bare repository

- GIVEN `~/Projects/h/.bare` is a bare repository with the worktree `~/Projects/h/main`
- WHEN the user runs `agents-bunker config list --json` in `h/main`
- THEN `context.project` is the path of `h/.bare`

#### Scenario: A submodule

- GIVEN `~/Projects/foo` has the submodule `lib`
- WHEN the user runs `agents-bunker config list --json` in `foo/lib`
- THEN `context.project` is the path of `foo/lib`

#### Scenario: A separate git folder

- GIVEN the `.git` file of `~/Projects/foo` names `~/Projects/foo-data`, which names no checkout, and `foo` has the linked worktree `foo@fix`
- WHEN the user runs `agents-bunker config list --json` in each of the two
- THEN each `context.project` is the path of the checkout itself

#### Scenario: The same key in two contexts

- GIVEN the current folder is a clone of `acme/foo`, which allows a push
- WHEN the user runs `agents-bunker config get services.github.allow.push`, and then the same with `--general`
- THEN the line of the first ends in `=true`, and the line of the second ends in `=false`

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=config::context_comes_from_the_folder) | test(=config::processes_of_a_project_print_as_the_key_for_all) | test(=config::project_of_a_folder_needs_both_sides) | test(=config::project_table_through_a_link_of_a_session_has_no_effect) | test(=write_set::changed_link_beside_the_project_gives_no_variables) | test(=jail::place_that_one_side_names_gives_no_variable)'`

### `config:get-shows-replaced-values` — Get shows the replaced values

When the user passes `--all-levels` to `agents-bunker config get`, the program MUST print one line for each place that sets the key, the highest level first.

The first line is the value in use. A key that `config list` cannot print in the context is a usage error that names `agents-bunker config options`. The key of a table with free names, and `session.env`, are valid when `config list` prints a line for the table or for one of its entries.

#### Scenario: Which file wins

- GIVEN the user level and a project set the same key
- WHEN the user runs `agents-bunker config get <key> --all-levels --project acme/foo`
- THEN three lines name the project, the user, and the default value, in this order

Verify: `cargo nextest run --test acceptance -E 'test(=config::get_shows_replaced_values)'`

### `config:options-lists-every-setting` — Options lists every setting

When the user runs `agents-bunker config options`, the program MUST print each available key with its type, its accepted values, its default, and its meaning.

#### Scenario: Find a setting

- GIVEN the user does not know the name of a key
- WHEN the user runs `agents-bunker config options jail`
- THEN each key under `jail` is in the output with its type, accepted values, default, and meaning

Verify: `cargo nextest run --test acceptance -E 'test(=config::options_lists_every_setting)'`

### `config:reads-work-on-both-sides` — Each read command works on both sides of the jail

The program MUST run each command that only reads the configuration both on the host and in the jail, with the same values.

#### Scenario: An agent reads its limits

- GIVEN an agent runs in the jail
- WHEN it runs `agents-bunker config list --json`
- THEN the output equals the one of the host for the same folder

Verify: `cargo nextest run --test acceptance -E 'test(=config::reads_work_on_both_sides)'`

### `config:migrate-prints-the-current-format` — Migrate prints the current format

When the user runs `agents-bunker config migrate`, the program MUST print the configuration in the format of the installed version on stdout and change no file.

If the configuration has an older format, then each other command that reads it stops with exit code 78 and names `config migrate`, except `agents-bunker doctor`, which reports it as an error with `config migrate` as the next step, and `agents-bunker gateway run`, which opens no port, by `setup:gateway-refuses-a-broken-start`.

#### Scenario: A generated file

- GIVEN `config.toml` has format 1, another tool generates it, and the installed version uses format 2
- WHEN the user runs `agents-bunker config migrate`
- THEN stdout holds a valid configuration of format 2 with the same meaning, stderr lists each change, and `config.toml` is unchanged

Verify: `cargo nextest run --test acceptance -E 'test(=config::migrate_prints_the_current_format)'`
