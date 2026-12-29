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

The start of an agent puts its agent file in use for that session only.

#### Scenario: An unknown program

- GIVEN no agent file names `htop`
- WHEN the user runs `agents-bunker run -- htop`
- THEN `htop` runs in the jail with the default layout and no agent file

Verify: `cargo nextest run --test acceptance -E 'test(=agents::profile_is_chosen_by_name_or_command)'`

### `agents:agent-file-extends-another` — An agent file can extend another

Where an agent file names another one in `extends`, the program MUST take each field that the file does not set from the other one, and join the lists of both.

#### Scenario: A wrapper around an agent

- GIVEN the user writes `agents/my-wrapper.toml` with `extends = "codex"`, its own command, and one writable folder
- WHEN the user runs `agents-bunker run -- my-wrapper`
- THEN the jail opens the folders of `codex` and the one of the wrapper

Verify: `cargo nextest run --test acceptance -E 'test(=agents::agent_file_extends_another)'`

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

A provider key in a variable is another login and does not count.

The hidden file follows `tokens:secret-file-is-hidden-in-the-jail`.

A login in the same file as the state of its agent stays visible, and `agents:needed-login-is-an-accepted-risk` covers it.

#### Scenario: An agent that takes its token from the caller

- GIVEN Claude Code gets its token from the caller, and its login file is on the host
- WHEN it runs in the jail, and a program of the host replaces the login file during the session
- THEN it answers a prompt, and no file in the jail holds the login, before and after the change

Verify: `cargo nextest run --test acceptance -E 'test(=agents::login_is_hidden_where_possible)'`

### `agents:token-variable-is-handed-over` — A login token leaves the environment

Where an agent file names a login variable, `agents-bunker run` MUST hand its value to the agent through an inherited pipe and remove the variable from each environment in the jail.

#### Scenario: A command of the agent searches for the token

- GIVEN the caller sets the login variable of Claude Code
- WHEN a command that the agent starts reads the environment of every process in the jail
- THEN no environment holds the token, and the agent is logged in

Verify: `cargo nextest run --test acceptance -E 'test(=agents::token_variable_is_handed_over)'`

### `agents:needed-login-is-an-accepted-risk` — A login that must be visible is a stated risk

Where an agent or a tool needs its login file in the jail, its catalog file MUST name the file and the reason, and `agents-bunker doctor agents` lists both as an accepted risk.

The jail shows the login file of the host itself and never a copy, because a copy is out of date after the agent renews its login.

#### Scenario: An agent that renews its own login

- GIVEN Codex writes a new login into its file, and the old one stops working
- WHEN the user runs `agents-bunker doctor agents`
- THEN the output names the file and that reason, and the check passes

#### Scenario: A login that an agent renews in the jail

- GIVEN a made-up agent has a login file with a `visible_reason`
- WHEN a session of that agent writes a new login into the file
- THEN the file on the host holds the new login

Verify: `cargo nextest run --test acceptance -E 'test(=agents::needed_login_is_an_accepted_risk)'`

### `agents:agent-uses-no-server-outside` — An agent uses no server outside the jail

The jail MUST keep each agent away from a server of that agent that runs outside the jail, and show no file and no socket through which the agent finds or enters such a server.

Such a server runs the tools of the agent, so its commands would run outside the jail. The rule also holds where a command in the jail starts the agent itself, and where the server starts or replaces its files during the session.

#### Scenario: A server of OpenCode on the host

- GIVEN a server of OpenCode runs on the host, and its files hold its address and its password
- WHEN a session starts OpenCode, with `agents-bunker run` or from a command in the jail
- THEN OpenCode works, that server receives no request, and no file in the jail holds the password

#### Scenario: A server of Codex starts during the session

- GIVEN a session of Codex runs in the jail
- WHEN the shared server of Codex starts on the host and opens its socket
- THEN the socket does not exist in the jail

Verify: `cargo nextest run --test acceptance -E 'test(=agents::agent_uses_no_server_outside)'`

### `agents:agent-project-files-are-protected` — The settings of the agent in a project are protected

Each shipped agent file MUST list the project files through which its agent starts commands.

The file `claude` lists `.claude/settings.json`, `.claude/settings.local.json`, `.claude/hooks`, and `.mcp.json`. `write-set:protected-files-join-the-guard` protects the listed files in each session.

#### Scenario: A planted hook of an agent

- GIVEN the project holds the settings file of the agent, which can start a command
- WHEN a command in the jail writes to that file
- THEN the write fails

Verify: `cargo nextest run --test acceptance -E 'test(=agents::agent_project_files_are_protected)'`

### `agents:listed-agents-open-in-each-session` — A listed agent works in each session

Where the configuration lists an agent under `agents`, the jail MUST also open the paths of its agent file in each session, with each login file that has a `visible_reason`.

An agent that starts another one needs this. The user documentation lists the risk that each session then sees those login files.

#### Scenario: One agent starts another

- GIVEN `agents` holds `codex`
- WHEN a session of Claude Code runs `agents-bunker run -- codex`
- THEN Codex answers a prompt, and its state is still there in the next session

Verify: `cargo nextest run --test acceptance -E 'test(=agents::listed_agents_open_in_each_session)'`
