# Agents Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`agents:any-program-can-start-an-agent` — Any program can start an agent in the jail](#agentsany-program-can-start-an-agent--any-program-can-start-an-agent-in-the-jail)
  - [`agents:arguments-reach-the-command-unchanged` — The arguments reach the command unchanged](#agentsarguments-reach-the-command-unchanged--the-arguments-reach-the-command-unchanged)
  - [`agents:profile-is-chosen-by-name-or-command` — The profile comes from the flag or the command](#agentsprofile-is-chosen-by-name-or-command--the-profile-comes-from-the-flag-or-the-command)
  - [`agents:agent-file-extends-another` — An agent file can extend another](#agentsagent-file-extends-another--an-agent-file-can-extend-another)
  - [`agents:agent-file-holds-only-its-own-needs` — An agent file holds only the needs of its agent](#agentsagent-file-holds-only-its-own-needs--an-agent-file-holds-only-the-needs-of-its-agent)
  - [`agents:login-is-hidden-where-possible` — The login is hidden where the agent can work without the file](#agentslogin-is-hidden-where-possible--the-login-is-hidden-where-the-agent-can-work-without-the-file)
  - [`agents:token-variable-is-handed-over` — A login token leaves the environment](#agentstoken-variable-is-handed-over--a-login-token-leaves-the-environment)
  - [`agents:needed-login-is-an-accepted-risk` — A login that must be visible is a stated risk](#agentsneeded-login-is-an-accepted-risk--a-login-that-must-be-visible-is-a-stated-risk)
  - [`agents:agent-uses-no-server-outside` — An agent uses no server outside the jail](#agentsagent-uses-no-server-outside--an-agent-uses-no-server-outside-the-jail)
  - [`agents:session-changes-no-code-of-its-agent` — A session changes no code of its agent on the host](#agentssession-changes-no-code-of-its-agent--a-session-changes-no-code-of-its-agent-on-the-host)
  - [`agents:sessions-have-a-folder-of-their-own` — The sessions of an agent have a folder of their own](#agentssessions-have-a-folder-of-their-own--the-sessions-of-an-agent-have-a-folder-of-their-own)
  - [`agents:agent-project-files-are-protected` — The settings of the agent in a project are protected](#agentsagent-project-files-are-protected--the-settings-of-the-agent-in-a-project-are-protected)
  - [`agents:listed-agents-open-in-each-session` — A listed agent works in each session](#agentslisted-agents-open-in-each-session--a-listed-agent-works-in-each-session)

<!--TOC-->

## Purpose

What the program knows about each coding agent, as one agent file per agent in the catalog. The jail itself belongs to `SPEC-jail.md`. The fields of an agent file are in [the interface contract](./SPEC-agents/interface-contract.md).

## Requirements

### `agents:any-program-can-start-an-agent` — Any program can start an agent in the jail

The program MUST start each command that a caller passes to `agents-bunker run`, with an agent file or with none.

#### Scenario: A session manager starts the agent

- GIVEN a session manager of the user starts its agent through a configurable command
- WHEN the user sets that command to `agents-bunker run --profile claude -- claude`
- THEN the agent runs in the jail, and the session manager needs no knowledge of the jail

Verify: `cargo nextest run --test acceptance -E 'test(=agents::any_program_can_start_an_agent)'`

### `agents:arguments-reach-the-command-unchanged` — The arguments reach the command unchanged

The program MUST give the command each argument that follows its name, unchanged and in the same order, a first `--` included.

A flag of `agents-bunker run` stands before the command, and a `--` before the command is optional. The `args` of an agent file come before the arguments of the caller.

#### Scenario: A command with its own separator

- GIVEN the program `show-args` prints each of its arguments on one line
- WHEN the user runs `agents-bunker run show-args -- --help --profile x`
- THEN the output is `--`, `--help`, `--profile`, and `x`, and `agents-bunker` prints no help

Verify: `cargo nextest run --test acceptance -E 'test(=agents::arguments_reach_the_command_unchanged)'`

### `agents:profile-is-chosen-by-name-or-command` — The profile comes from the flag or the command

When the caller passes no `--profile`, `agents-bunker run` MUST use the agent file whose `command` is the base name of the command, and none when no file matches.

The start of an agent puts its agent file in use for that session only. The login files that it hides stay hidden in each other session too, by `agents:login-is-hidden-where-possible`. Where several agent files name the same command, the one that has the name of the command counts. Where none has it, the start stops with exit code 78 and names the files and `--profile`. The user documentation says that `--profile` picks another file.

#### Scenario: An unknown program

- GIVEN no agent file names `htop`
- WHEN the user runs `agents-bunker run -- htop`
- THEN `htop` runs in the jail with the default layout and no agent file

#### Scenario: Two files with one command

- GIVEN the user writes `agents/my-codex.toml`, which extends `codex` and keeps its command
- WHEN the user runs `agents-bunker run -- codex`, and then `agents-bunker run --profile my-codex -- codex`
- THEN the first session uses the file `codex`, and the second one uses `my-codex`

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=agents::profile_is_chosen_by_name_or_command) | test(=agents::file_with_the_name_of_the_command_counts)'`

### `agents:agent-file-extends-another` — An agent file can extend another

Where an agent file names another one in `extends`, the program MUST take each field that the file does not set from the other one, and join the lists of both, which count as one file.

A path is closed where one of the two files closes it, except a place that `jail:user-extends-the-layout` opens. It also joins the tables of both, such as `env`, and where both set the same key, the value of the file that extends wins. Where an entry of `session_files` in each file leads to the same file when the session starts, with the variables filled in and the links resolved, only the entry of the file that extends counts. It replaces the other one as a whole, and the program does not join the content, so the user writes the full content. Where the started agent file and one under `agents` each have an entry for the same file, the entry of the started one counts, as a whole. A field that another one requires can come from either file, such as `login.pipe_env` with `login.token_env`. An agent file of the user with the name of a shipped file can name that same name in `extends`. It then takes each unset field from the shipped file, and it counts at each start of that agent with no `--profile`. Another file that extends this name takes its fields from the file of the user. Where a file names itself and no shipped file has that name, or where several files extend each other in a circle, the start stops with exit code 78 and names the files.

#### Scenario: A wrapper around an agent

- GIVEN the user writes `agents/my-wrapper.toml` with `extends = "codex"`, its own command, one writable folder, and an entry of `session_files` for `~/.claude.json`, `agents` holds `claude`, and the user writes `agents/claude.toml` with only `version`, `description`, `extends = "claude"`, `args`, and another entry for that file
- WHEN the user runs `agents-bunker run -- my-wrapper`, and then `agents-bunker run -- claude`
- THEN the first jail opens the folders of `codex` and the one of the wrapper, and `~/.claude.json` there holds only the content of the wrapper. The second one opens the folders of the shipped file `claude`, `claude` gets the `args` of the user, and `~/.claude.json` there holds only the content of `agents/claude.toml`

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=agents::agent_file_extends_another) | test(=agents::agent_file_extends_the_shipped_one_of_its_name)'`

### `agents:agent-file-holds-only-its-own-needs` — An agent file holds only the needs of its agent

The project MUST state each rule of the jail and of the gateway once, outside the agent files.

A shipped agent file names no path that the default layout of the jail or the credential list also names, and no folder above such a path. The login files of its own agent, the folders of that agent that hold them, and the paths of its `session_files` are the exception.

#### Scenario: A rule for every agent

- GIVEN the shipped agent files, the default layout of the jail, and the file `checks/credentials`
- WHEN a reader compares the paths that each agent file names with the other two
- THEN only the login files of that agent stand in both, and the jail of each agent hides `~/.ssh`

Verify: `cargo nextest run --test acceptance -E 'test(=agents::agent_file_holds_only_its_own_needs)'`

### `agents:login-is-hidden-where-possible` — The login is hidden where the agent can work without the file

Where an agent can use the login of the user with no login file in the jail, its agent file MUST hide that file.

A provider key in a variable is another login and does not count. A shipped agent file shows only the parts that its agent needs, and never a whole folder that can hold a login. So a login that the host creates during a session stays hidden, except in a folder or a repository that the session can write, by `tokens:secret-file-is-hidden-in-the-jail`. A folder of `agents:sessions-have-a-folder-of-their-own` has its own login. Where a token hides a login file, `agents:token-variable-is-handed-over` holds. The hidden file follows `tokens:secret-file-is-hidden-in-the-jail`. The jail hides it in each session, for each agent file of the catalog and of the user, in use or not, also for a plain command. A reason counts only where its agent file is in use or listed under `agents`. In each other session, the jail hides that login file too. Except where a token hides it, a login file that an agent file in use or listed under `agents` shows with its reason stays visible, also where an agent file that is neither in use nor listed hides it. A reason opens no login file of the host in a folder that an agent file names under `hidden_folders`. A login file in a folder of `session.folders` is not one of the host. Where two agent files that are both in use or listed under `agents` disagree on a login file that is not missing, the start stops with exit code 78. To disagree means that one shows the file with its reason, and the other one names it under `login.files` with no reason that covers it. The message names both agent files and the login file, and says to take one of the two agents out of `agents`, and not the one that the session starts. For an agent file that is not in use, a missing folder of its login file, or a variable in the path of that file that is unset, empty, relative, holds a `..` part, or names no folder, stops nothing. In a list, `jail:variables-can-name-folders` holds. For an agent file that is not in use, a variable in the path of a login file has the value of the caller. Where the agent file is in use and names the variable under `session.folders`, such as `CODEX_HOME`, the session hides the file in the folder of the caller too, except where it uses that folder.

Where the settings of an agent stand in a repository, the user documentation says to end the sessions there before a login on the host, or to use a login token and delete the login file. It also says to move the login file out of the repository, for example with a real folder at the place of the link, such as `~/.claude`, and to link only the other files in it. To move only the file behind a link is not enough, because Claude Code writes its login at the same place again. Where the user needs such a login in a session, the user documentation names an own agent file with a reason, in use or listed under `agents`, and no line of `jail.show`. Such a reason opens no login in a folder under `hidden_folders`, such as `~/.codex`, because each session hides the whole folder, so the agent finds no login there. An own agent file that extends `claude` cannot show the login of the host. The ways out are the login of the sessions, or an own agent file with no `extends`. Where the own file is listed, a start of an agent whose file hides that login then stops. The check `no-credentials` of `agents-bunker doctor jail` finds the default places of common tools. A login in the same file as the state of its agent stays visible, and `agents:needed-login-is-an-accepted-risk` covers it.

#### Scenario: An agent that takes its token from the caller

- GIVEN Claude Code gets its token from the caller, and one login file is on the host and another one in the folder of its sessions
- WHEN it runs in the jail, a command writes a file into that folder, and a program of the host replaces both files during the session
- THEN it answers a prompt, the write fails, and no file in the jail holds a login, before and after the change

#### Scenario: A line that names the login of the host

- GIVEN an agent file has a `visible_reason`, and names under `login.files` one file in the folder of its sessions and `~/.foo/login` of the host. Only the second file exists
- WHEN the user starts that agent, and then again with `~/.foo/login` under `jail.show`
- THEN no command in the first session can read the login of the host. The second exit code is 78, and stderr names the file and says to take it out of `jail.show`

#### Scenario: A login of an agent in a repository

- GIVEN `~/.claude` is a link to a real folder in the repository `~/Projects/a`, which holds `.credentials.json`. `~/Projects/b` is another repository, and no agent is listed
- WHEN a plain command and a session of Codex in `b` read that file at its real place. The user then starts a plain command in `a`, again with a link to nothing in place of the file, and again with nothing there
- THEN both reads fail. The first two starts in `a` have the exit code 78, and stderr names the file and the ways out of its message each time. The last one starts

#### Scenario: A login that comes later

- GIVEN the home folder holds no login file of an agent, and `~/.codex` is a link to a missing folder in `~/Projects/dotfiles`, where no session starts
- WHEN for each shipped agent file, a session runs, the host creates the login file of that agent at its default place, and a command in the session searches for its content
- THEN no search finds it

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=agents::login_is_hidden_where_possible) | test(=agents::token_closes_the_folder_of_logins) | test(=agents::login_that_comes_later_stays_hidden) | test(=agents::reason_covers_only_the_login_of_the_sessions)'`

### `agents:token-variable-is-handed-over` — A login token leaves the environment

Where an agent file names a login variable, `agents-bunker run` MUST hand its value to the agent through an inherited pipe and remove the value of the caller from each environment in the jail. An empty variable counts as not set. Each session removes the value that the caller gives to the login variable of each agent file of the catalog and of the user, in use or not, also for a plain command, and only a started agent whose file names it gets the value. A value under `env` stays, by `jail:configuration-sets-variables`, except in a session of the agent itself, which gets it in the same way as the value of the caller. The user documentation says that a script or an own command that calls such an agent inside a plain session gets no token, and that the user starts the script on the host with the agent file, by `--profile`, because `agents-bunker run` inside a running session gives no token either. It also says that an own agent file gets the token only where it names `login.token_env` and `login.pipe_env`, itself or through `extends`. A token of an agent that is in use or listed under `agents` hides each login file that its agent file otherwise shows, also a missing one, and also where another agent file shows it with a reason. This is no disagreement by `agents:login-is-hidden-where-possible`. Where such a file belongs in a folder that the program keeps under `session.folders`, the session has an empty and read-only folder in its place, with the variable set as always, also where a line names it or a place in it. A token neither empties a folder of the caller nor makes it read-only. A key under `logins` counts as a token here also where the session does not read its source. A value of the login variable that the configuration, a project, an agent file, a tool file, or a service file sets is a value under `env` here and in `tokens:agent-login-has-a-source`, and it counts as a token too, in each session that it reaches. Where `jail.remove_env` names the login variable, the value of the caller does not count. A value under `env` and a key under `logins` still count. With none of them, the login stays visible with its reason. The user documentation says: where a session gets a token, take the line for the login file out of the own agent file. It also says that a login that somebody makes in such a session does not stay, and that an own agent file that gives the whole state folder of its agent under `session.folders` has an empty one with a token.

#### Scenario: A command of the agent searches for the token

- GIVEN the caller sets the login variable of Claude Code
- WHEN a command that the agent starts reads the environment of every process in the jail
- THEN no environment holds the token, and the agent is logged in

#### Scenario: A session of another agent

- GIVEN the caller sets the login variable of Claude Code to `one`
- WHEN a session of Codex runs, and a command reads the environment of every process in the jail
- THEN no environment holds that variable or `one`

#### Scenario: A plain command with a login variable

- GIVEN the caller sets the login variable of Claude Code to `one`
- WHEN the user runs `agents-bunker run -- env`
- THEN the exit code is 0, and the output holds neither that variable nor `one`

Verify: `cargo nextest run --test acceptance -E 'test(=agents::token_variable_is_handed_over)'`

### `agents:needed-login-is-an-accepted-risk` — A login that must be visible is a stated risk

Where an agent needs its login file in the jail, its agent file MUST name the file and the reason, and `agents-bunker doctor agents` lists both as an accepted risk.

The jail shows the login file itself and never a copy, because a copy is out of date after the agent renews its login. The reason alone never opens a login file of the host for writing, because a session could then change the login of the host. A line of `write` that matches the visible file, or a folder above it, opens it for writing, under `jail.write` and in the agent file. A line of `show` for the file itself keeps it read-only, also against `jail.write`, except where a line of `write` in the same file matches the file itself, by `jail:user-extends-the-layout`. With no line of `write`, it is read-only. The program creates no missing login file of the host. The user documentation says that a user who opens a folder for writing also opens a visible login in it, so a session can then change the login of the host. It says that an agent with a read-only login cannot save a renewed one, that the login of the host can then get lost, and that the login of the sessions is the better way. It also says to log in once on the host first where the login file does not exist yet, because a login that the agent makes in a session is otherwise gone at its end, except where a line of `write` opens the folder of the file. For an agent with a folder of `agents:sessions-have-a-folder-of-their-own`, it is the login file in that folder, which the user makes with one login in a session. Where a session can write such a file, the user documentation says in plain words that a command can put another account there, for each agent, and that later conversations then go to that account. For the commands of Codex, `shipped-files:codex-commands-cannot-read-the-login` holds.

#### Scenario: An agent that renews its own login

- GIVEN Codex has a login in the folder of its sessions and renews it there
- WHEN the user runs `agents-bunker doctor agents`
- THEN the output names the file and that reason, and the check passes

#### Scenario: A login that an agent renews in the jail

- GIVEN the agent `foo` has a login file with a `visible_reason` in the folder of its sessions, and `bar`, with only a cache under `session.folders`, has one at `~/.bar/login`, which it also names under `write`
- WHEN two sessions of `foo` run, the first one replaces its file with a new login, and a session with no agent file searches for it. A session of `bar` then writes a new login into its file
- THEN both files on the host hold the new logins, the second session of `foo` reads its login, and the search finds nothing

#### Scenario: The folder of the sessions in an argument

- GIVEN the agent file `foo` sets `FOO_HOME = "data"` under `session.folders`, and its `args` hold `--deny={"{$FOO_HOME}"=1}`
- WHEN the user starts that agent with `XDG_DATA_HOME` set to the existing folder `/srv/a, b`, and then to the existing folder `/srv/a"b`
- THEN the first time, the agent gets one argument, `--deny={"/srv/a, b/agents-bunker/clients/foo/data"=1}`, and the path in the argument exists in the session. The second time, the exit code is 78, stderr names the path, and no agent starts

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=agents::needed_login_is_an_accepted_risk) | test(=agents::folder_of_the_sessions_stands_in_an_argument) | test(=agents::login_that_an_agent_renews_is_the_one_of_the_host) | test(=agents::sessions_share_one_login)'`

### `agents:agent-uses-no-server-outside` — An agent uses no server outside the jail

Where no line opens the folder of a server or a file in it, the jail MUST keep each agent away from a server of that agent that runs outside the jail, and show no file and no socket through which the agent finds or enters such a server.

Such a server runs the tools of the agent, so its commands would run outside the jail. The rule also holds where a command in the jail starts the agent itself, and where the server starts or replaces its files during the session. An agent file names the folders that lead to such a server under `hidden_folders`. The field also takes a folder that holds a login of the agent. Each session hides them as a folder that a `!` line with no wildcard names, for each agent file of the catalog and of the user, in use or not, also for a plain command. A folder that an agent file in use names, also through `extends`, counts as closed by a `!` line of this file, by `jail:user-extends-the-layout`, also where another agent file names it. So a line of the configuration with no wildcard for a path inside it opens that path, and `session_files` and `session.folders` of this file hold there. No line opens such a folder as a whole, and none opens a part of it where no agent file in use names it. A missing one follows `jail:missing-path-is-handled-by-its-kind`. Where the program cannot create it, `jail:failed-start-runs-nothing` holds, and stderr names the path. Where it creates none, nothing stops and no message comes, also where a variable names no folder. The user documentation says that a session of another agent does not see the settings and the logins of OpenCode, Codex, and pi on the host, also where the user opened a folder above them, and that a copy of a shipped agent file with no `hidden_folders` hides nothing. It also says that a hidden folder does not close the port of the server, where the password is all that protects the server. For a folder behind a link that stops a start, it says to make a real folder at that place and to link the single files in it.

#### Scenario: A server of OpenCode on the host

- GIVEN a server of OpenCode runs on the host, and its files hold its address and its password
- WHEN a session starts OpenCode, with `agents-bunker run` or from a command in the jail
- THEN OpenCode works, that server receives no request, and no file in the jail holds the password

#### Scenario: A server of Codex starts during the session

- GIVEN a session of Codex runs in the jail
- WHEN a shared server of Codex starts on the host, and another one in a second session
- THEN neither socket exists in the first session

#### Scenario: A plain command and a server on the host

- GIVEN `~/.config/git` exists and holds no `credentials`, the user opens `~/.config` and `~/.local/state` for writing, a server of OpenCode runs on the host, and no agent file is in use
- WHEN a command searches both opened folders for the password, writes `~/.config/a`, and searches again after the host replaced both files of the server
- THEN the session starts, the write passes, and no search finds the password

#### Scenario: A list or a variable names a hidden folder

- GIVEN an agent file names `FOO_HOME` under `session.folders` and `~/.foo` under `hidden_folders`, `~/.foo` holds `login` and `a/b`, and the user has `["~/", "~/.foo/", "~/.foo/a/"]` under `jail.show`
- WHEN the user starts that agent, then `agents-bunker run -- sh`, and then that agent again with `FOO_HOME` set to `~/.foo/a` and `~/.foo/a/` under `jail.write`
- THEN the first session reads only `a/b` in `~/.foo`, and the second one reads nothing there. The third exit code is 78, and stderr names `FOO_HOME` and the ways out, and no line to add

#### Scenario: A host with no OpenCode

- GIVEN neither `~/.config` nor `~/.local/state` holds `opencode`, and `~/.config/git` exists and holds no `credentials`
- WHEN a session with no list for these folders starts and ends, the user opens both for writing, a server of OpenCode starts on the host during the next session, and a command there searches both folders for the password
- THEN no `opencode` folder exists after the first session, the second one starts, and the search finds nothing

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=agents::agent_uses_no_server_outside) | test(=agents::codex_uses_no_server_outside) | test(=agents::each_session_hides_the_server_of_another_agent) | test(=agents::list_or_variable_opens_no_hidden_folder) | test(=agents::missing_hidden_folder_stops_nothing)'`

### `agents:session-changes-no-code-of-its-agent` — A session changes no code of its agent on the host

Where an agent on the host starts a command or loads code from a file, its shipped agent file MUST keep a session from each change of that file, and from the creation of a missing one.

This covers settings, extensions, plugins, the scripts of hooks, and the program of the agent itself where it stands in the home folder. The agent file names the parts of the state that a session writes. Each other part is read-only, private, or not shown, and the whole folder of the agent on the host is never writable. A folder that the user opens by `agents:sessions-have-a-folder-of-their-own` is the exception. A failed write of the agent does not stop the session. Where an agent stops because it cannot write its settings, the jail shows a private copy of that file. The user documentation says that the user changes the settings of the host outside the jail.

#### Scenario: A missing folder of the state

- GIVEN `~/.claude` on the host has a `settings.json` and no folder `workflows`
- WHEN a session of Claude Code writes to `settings.json`, and then creates `workflows` with a file in it
- THEN the first write fails, and `~/.claude` on the host has the old `settings.json` and no `workflows`

#### Scenario: The scripts of another state folder

- GIVEN `CLAUDE_CONFIG_DIR` names `~/.claude-work`, which holds `settings.json`, `hooks/check`, `statusline-command.sh`, `statusline.sh`, an empty `sessions`, and no login
- WHEN a session of Claude Code reads each of the four files, writes to each, and then writes `projects/a` and `sessions/a` there, first with the shipped file, and then with and without a token, with an agent file of the user that extends `claude` and holds `write = ["$CLAUDE_CONFIG_DIR/", "$CLAUDE_CONFIG_DIR/sessions/"]`
- THEN each read passes, each write to one of the four files fails, and `projects/a` is on the host each time. `sessions/a` is not there after the first session, and it is there after each other one

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=agents::session_changes_no_code_of_its_agent) | test(=agents::session_reads_the_scripts_of_its_agent)'`

### `agents:sessions-have-a-folder-of-their-own` — The sessions of an agent have a folder of their own

Where an agent file names a variable or a path under `session.folders`, the sessions of that agent MUST use a folder of their own, which an agent on the host does not use.

The program creates that folder with the mode 0700 before the start, and shows it writable, except where `agents:token-variable-is-handed-over` gives an empty one. Its files stay for the next session. The program sets the variable to it, except where `env` sets the variable. That value wins, and nothing stops. In each path of each agent file in use that gives this key, and only there, the variable stands for the folder that the session uses. For a hidden login file, `agents:login-is-hidden-where-possible` adds the folder of the caller. In a list of the user, it has the value of the caller, by `jail:variables-can-name-folders`. Where the agent file names a path, no variable is set, and the jail shows the folder at that path, except where `jail:links-stay-links` stops the start, and also behind a link that the session cannot change. The host folder behind the link stays as it is. The folder of the sessions stands there also where a line of the user opens a folder above. It stays writable below a protected folder, by `jail:read-only-inside-writable`. A protected path that names it or a place in it wins over it, and so does a hidden path, except where the agent file names the same folder under `hidden_folders`, and the next paragraph does not apply. The user hides a file in such a folder by its path in the jail, for example with the line `!~/.tool/private` of `jail.show`, and the program looks for the file in the folder of the sessions. A line with the place of that folder on the host does not hide the file at `~/.tool`. The folder belongs to the file that sets the field, so an agent file that extends it uses the same one. This holds for each agent file in use. The jail shows nothing else of `$XDG_DATA_HOME/agents-bunker/`, except the folders of the enabled services, also where a list opens a folder above it or a part of it. A value that starts with `/`, `~/`, or `$`, or that holds a `..` part, is an error in the agent file, and the start stops by `catalog:broken-entry-is-named`. The message names the other way to use a folder of the host: an own agent file that extends the shipped one, the variable set by the caller, and a line that opens that folder for writing.

Where the caller set the variable, the session uses the folder of the caller only where the configuration or an agent file of the user opens it, for example with `write = ["$CODEX_HOME/"]`. With no token, the login file in that folder is then visible with its reason, and writable where the line is one of `write`, and the stop for a hidden login file does not come. An agent on the host that uses the same folder shares this login with the session. Where no line opens the folder, and `env` sets the variable, the value under `env` wins, and nothing stops, because the value of the caller has no effect. In each other case, the start stops with exit code 78 before anything starts. The message names the variable and both ways, which are to unset it or to list it, and shows the line to add, in the agent file of the user that is in use. Where a shipped file is in use, it names an own agent file with the same name that extends it. For a folder under `hidden_folders`, for the data folder and the state folder of agents-bunker, and for each folder inside one of them, also through a link or by its real place, no line helps, so the start stops, except in the case with `env` above. This holds also for the folder that the program gives to the same agent. The message then names these ways and no line: to unset the variable, to set another folder, or, for `hidden_folders`, to use an own copy of the agent file. A value that is empty, relative, or the home folder itself stops with 78 too, except where `env` sets the variable. Protected and hidden paths win over that list, so a folder of the caller below a protected folder is read-only. The user documentation says that a session can write such a folder, so an agent that reads it outside the jail can start a command from there. This paragraph does not cover a start inside the jail, which keeps the view of the session, by `jail:run-inside-the-jail-runs-as-is`.

Where a login file of the agent belongs in the folder, none of them is there, and `agents-bunker run` starts the agent with no login token, stderr shows `login.visible_reason` and the folder, and the start goes on. Where the token of another agent hides the login of the started agent, and that agent has no token, another message comes in its place, also where the login file exists. It names both agents, and says that a login in this session does not stay. It names two ways out: a token under `logins.<agent>`, or to take the other agent out of `agents`. The reason says why the agent needs a login there although the one on the host works, and where the settings and the extensions of the sessions stand. One of several login files is enough for no message, because an agent can keep its other logins, such as those of MCP servers, in a second file. The program asks nothing, copies nothing, and reads no login file. The user documentation says that a session of Codex or pi does not see the settings, the extensions, the MCP servers, and the older conversations of the host, that one of OpenCode does not see the older conversations, and that the user can copy files into the folder. It says never to start an agent on the host with the folder of the sessions, because a session can put a command there. A login of Codex in the key store of the desktop does not reach a session either, so this user also logs in once in a session. The next risk is true for Codex, pi, and OpenCode, and the user documentation names them. All sessions of that agent share the folder, so a command that one session plants there can run in a later session of another project, in the jail, with the variables of that project. The user documentation also says that, where `~/.local/share` is a link into a repository, the logins that agents-bunker keeps for its sessions stand there too, and a session in that repository can commit its own one. The way out is to keep that folder outside the projects folders.

#### Scenario: The first session

- GIVEN the user has a login and settings of Codex on the host, and no session of Codex ran yet
- WHEN the user runs `agents-bunker run -- codex`
- THEN stderr shows the reason and the folder of the sessions, `CODEX_HOME` in the session names that folder, and `~/.codex` does not exist there

#### Scenario: The folder of another agent

- GIVEN the user opens `~/.local/share` for writing, and `~/.local/share/agents-bunker` does not exist
- WHEN a session with no agent file creates `~/.local/share/agents-bunker/clients/codex/data/hooks.json`, with each missing folder, a session of Codex then starts and makes a login in its folder, and the first session, which still runs, searches `~/.local/share` for that login
- THEN the session of Codex does not have that file, and the search finds nothing

#### Scenario: One of two login files

- GIVEN an agent file names two login files in its folder of the sessions, with a reason, and the folder holds only the second one
- WHEN the user starts that agent, deletes the file, and starts the agent again
- THEN only the second start shows the reason and the folder

#### Scenario: A variable of the caller

- GIVEN an agent file of the user names `TOOL_HOME` under `session.folders`, `$TOOL_HOME/login` under `login.files` with a reason, and a login variable. `~/foo` and `~/bar` each hold a made-up `login`, and the caller sets `TOOL_HOME` to `~/foo`
- WHEN the user starts that agent, and then again with `write = ["$TOOL_HOME/"]` in that file, and a command writes a new login into `~/foo/login` and reads `~/bar/login`. The user then deletes `~/foo/login` and starts the agent with a token, and a command writes `~/foo/state`. At the end, the user starts that agent once with `TOOL_HOME` unset, sets it to the folder of the sessions of that agent, and starts it once more
- THEN the first exit code is 78, and stderr names `TOOL_HOME`, that line, and that agent file as its place. The second session starts, `~/foo/login` on the host holds the new login, and the read fails. The third one starts, and `~/foo/state` is on the host. The last exit code is 78, and stderr names `TOOL_HOME` and no line

#### Scenario: A login of the host below an opened folder

- GIVEN an agent file names `~/.tool/data` under `session.folders` and `hidden_folders`, a login of the host stands in that folder, and the folder of the sessions holds `private`. The file also has the key `~/.bar` under `session.folders`, which is a link to `/mnt/disk/bar`, a folder that no list names
- WHEN the user starts a session with `~/.tool/` under `jail.write`, which writes `~/.bar/a`, and one with `["~/.tool/", "!~/.tool/data/private"]` under `jail.show`
- THEN both sessions see the folder of the sessions at `~/.tool/data` and not the login, and the second one cannot read the content of `private`. The second one reads `~/.bar/a`, and `/mnt/disk/bar` on the host is unchanged

#### Scenario: A line of the user with the same variable

- GIVEN an agent file of the user names `TOOL_HOME` under `session.folders` and holds `write = ["$TOOL_HOME/"]`, `jail.show` holds `!$TOOL_HOME/private`, and both `~/foo` and the folder of the sessions hold `private`
- WHEN the caller sets `TOOL_HOME` to `~/foo` and starts the agent, and then starts it with the variable unset
- THEN the first session cannot read the content of `~/foo/private`, and the second one reads `private` in the folder of the sessions

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=agents::sessions_have_a_folder_of_their_own) | test(=agents::folder_of_the_sessions_is_closed_to_another_agent) | test(=agents::folder_of_the_sessions_stays_writable_below_a_protected_one) | test(=agents::folder_of_the_sessions_stands_behind_a_link_to_another_disk) | test(=agents::login_of_the_host_stays_hidden_below_an_opened_folder) | test(=agents::folder_of_the_sessions_wins_over_an_opened_folder) | test(=agents::one_login_file_is_enough) | test(=agents::line_for_a_folder_of_the_caller_belongs_into_the_agent_file) | test(=agents::token_closes_the_folder_of_logins) | test(=agents::line_of_the_user_takes_the_variable_of_the_caller) | test(=agents::shipped_agents_use_the_folder_of_their_sessions)'`

### `agents:agent-project-files-are-protected` — The settings of the agent in a project are protected

Each shipped agent file MUST list the project files through which its agent starts commands or lets a command run with no question.

The file `claude` lists `.claude/settings.json`, `.claude/settings.local.json`, `.claude/hooks`, and `.mcp.json`. The file `codex` lists `.codex/config.toml`, `.codex/hooks.json`, `.codex/hooks`, and `.codex/rules`. The file `pi` lists `.pi/settings.json`, `.pi/mcp.json`, and `.pi/extensions`. The file `opencode` lists `opencode.json`, `opencode.jsonc`, and in `.opencode` the same two names, `package.json`, `plugin`, `plugins`, `tool`, and `tools`. `write-set:protected-files-join-the-guard` protects the listed files in each session. The user documentation states two risks for each agent, beside the build scripts of a project, and names `protected_project_files` in the configuration for a user who wants more. A session can change the skills, the commands, and the subagents of a project, and one of them can start a command when the user later uses it outside the jail. The user sees such a change in git before a commit only where git tracks the folder. Codex and OpenCode also read such files in each folder from the root of the project down to the current folder, and the list covers only the root. For Claude Code, it states one more risk. A session can write a folder with the plugin file `.claude-plugin/plugin.json` into `.claude/skills` of the project. Claude Code outside the jail then starts the hooks of that folder at its next start in the project, if the user trusted the project, and nobody has to use the skill. The public page <https://code.claude.com/docs/en/plugins/loading> says this. It was read on 2026-12-29, and nobody tried it. The way out is to start the agent through `agents-bunker`, or to add `.claude/skills` to `protected_project_files`, which protects the folder only in a main checkout and only where it exists at the start. For Codex, it states one more risk. A command can plant a server for Codex in `.codex/config.toml` of a subfolder, a linked worktree, or a root where the file was missing at the start. The reason is that `write-set:protected-files-join-the-guard` protects a listed file only in each main checkout, and only where it exists at the start. Codex starts that server in the jail but outside its own sandbox, also for a new conversation in a running terminal. The server can then read the login of the sessions, because the refused folder of `shipped-files:codex-commands-cannot-read-the-login` stops only a direct read. It does not reach the login of the host in `~/.codex` where no line opens it. Where the caller chose another folder of the host in `CODEX_HOME`, it reaches the login there. The risk is accepted, because a question at each start is too high a price, and because pi and OpenCode have a login that each command can read. A look at `.codex` before a start finds only the file of an earlier session. The way out is the argument `'--config=projects={"/full/path/of/foo"={trust_level="untrusted"}}'`, which names the project as not trusted. It protects only the repository that it names, which must be the one where Codex starts. The path is that of the main checkout, also for a session in a linked worktree. The server then does not run, in `codex exec` and in a new conversation of a running terminal. For a start in a nested repository, also one that an agent made in a subfolder, the path is the folder of that repository. The price in the terminal is one Enter at each start and, with the default approval, a question before each command. By its public documentation, Codex also skips the settings, the hooks, and the rules of the project in `.codex`. An agent file that extends `codex` can hold the argument in `args`, beside those of the shipped file, and then serves this one repository only.

#### Scenario: A planted hook of an agent

- GIVEN the project holds the settings file of the agent, which can start a command
- WHEN a command in the jail writes to that file
- THEN the write fails

Verify: `cargo nextest run --test acceptance -E 'test(=agents::agent_project_files_are_protected)'`

### `agents:listed-agents-open-in-each-session` — A listed agent works in each session

Where the configuration lists an agent under `agents`, the jail MUST also open the paths and the `session_files` of its agent file in each session, with each login file that its `login.visible_reason` covers, except where a token hides it.

An agent that starts another one needs this. The user documentation lists the risk that each session then sees those login files. It says that a listed agent with a token has no token and no login file where it runs inside a session of another agent. The way out is to list an own agent file in its place that extends it and sets nothing else, and to log in once with `--profile <that file>`. Each command of the other sessions can then read that login. This does not work where the token comes from a variable of the caller. A wrapper that needs the browser login beside a listed agent with a token gets a login folder of its own under `session.folders`. Where more than one agent file in use or listed gives the same key of `session.folders`, the one that the session starts counts, where it gives the key, and then the first one in the order of `agents` that gives it. A file that gives the key the same folder as that one counts too. The session does not show the folder of the others. For a file that does not count, its lines with this key open nothing, and its reason covers no login file under this key. Where it gives this key another folder than the one that the session uses, it hides no login there, also with a token, and this is no disagreement. The user documentation says that a session uses the first of two listed accounts that differ, with no message, where it starts neither of them, that such a session has no login where the first one has a token, and that the order of `agents` is the way to choose.

#### Scenario: One agent starts another

- GIVEN `agents` holds `codex`, and Codex has a login in the folder of its sessions
- WHEN a session of Claude Code runs `agents-bunker run -- codex`
- THEN Codex answers a prompt, and its state is still there in the next session

Verify: `cargo nextest run --test acceptance -E 'test(=agents::listed_agents_open_in_each_session)'`
