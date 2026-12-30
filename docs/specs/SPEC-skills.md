# Skills Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`skills:two-skills-are-shipped` — The program ships two skills](#skillstwo-skills-are-shipped--the-program-ships-two-skills)
  - [`skills:skills-land-for-the-user` — The skills land for the user](#skillsskills-land-for-the-user--the-skills-land-for-the-user)
  - [`skills:skills-match-the-program` — The skills match the version of the program](#skillsskills-match-the-program--the-skills-match-the-version-of-the-program)
  - [`skills:setup-skill-covers-the-whole-life` — The setup skill covers the whole life of the program](#skillssetup-skill-covers-the-whole-life--the-setup-skill-covers-the-whole-life-of-the-program)
  - [`skills:setup-skill-fits-each-kind-of-user` — The setup skill fits each kind of user](#skillssetup-skill-fits-each-kind-of-user--the-setup-skill-fits-each-kind-of-user)
  - [`skills:setup-skill-researches-an-unknown-tool` — The setup skill writes a file for an unknown tool](#skillssetup-skill-researches-an-unknown-tool--the-setup-skill-writes-a-file-for-an-unknown-tool)
  - [`skills:setup-skill-checks-the-agents` — The setup skill checks each agent](#skillssetup-skill-checks-the-agents--the-setup-skill-checks-each-agent)
  - [`skills:setup-skill-proposes-the-personal-values` — The setup skill proposes the settings for private values](#skillssetup-skill-proposes-the-personal-values--the-setup-skill-proposes-the-settings-for-private-values)
  - [`skills:setup-skill-names-the-host-conditions` — The setup skill names what a service needs from the host](#skillssetup-skill-names-the-host-conditions--the-setup-skill-names-what-a-service-needs-from-the-host)
  - [`skills:setup-skill-offers-a-git-practice` — The setup skill offers a git practice](#skillssetup-skill-offers-a-git-practice--the-setup-skill-offers-a-git-practice)
  - [`skills:use-skill-explains-a-refusal` — The use skill explains a refusal](#skillsuse-skill-explains-a-refusal--the-use-skill-explains-a-refusal)
  - [`skills:skill-in-the-jail-only-proposes` — A skill in the jail only proposes](#skillsskill-in-the-jail-only-proposes--a-skill-in-the-jail-only-proposes)
  - [`skills:issue-report-needs-a-yes` — An issue report needs a yes](#skillsissue-report-needs-a-yes--an-issue-report-needs-a-yes)
- [Unenforced](#unenforced)

<!--TOC-->

## Purpose

The instructions that the program gives to a coding agent, as two skills: one that helps the user to set up and maintain the program, and one that helps an agent that works in the jail. The names and the commands are in [the interface contract](./SPEC-skills/interface-contract.md).

## Requirements

### `skills:two-skills-are-shipped` — The program ships two skills

The program MUST ship the skills `agents-bunker-setup` and `agents-bunker-use`, and print each one with `agents-bunker skill show <name>`.

#### Scenario: An agent with no installed skill

- GIVEN no skill of the program is installed
- WHEN an agent runs `agents-bunker skill show agents-bunker-use`
- THEN stdout holds the whole skill

Verify: `cargo nextest run --test acceptance -E 'test(=skills::two_skills_are_shipped)'`

### `skills:skills-land-for-the-user` — The skills land for the user

When the user accepts it in `agents-bunker setup skills`, the program MUST install both skills in the skill folders of the user for each configured agent, and in no project.

A configured agent is one that the configuration lists under `agents`, or whose command is on the host.

#### Scenario: Two agents

- GIVEN the user uses Claude Code and Codex
- WHEN the user runs `agents-bunker setup skills --yes`
- THEN both agents find both skills in each project, and no repository changed

Verify: `cargo nextest run --test acceptance -E 'test(=skills::skills_land_for_the_user)'`

### `skills:skills-match-the-program` — The skills match the version of the program

If an installed skill comes from another version of the program, then `agents-bunker doctor agents` MUST warn and name the command that updates it.

#### Scenario: After an update

- GIVEN the program moved to a new version, and the skills did not
- WHEN the user runs `agents-bunker doctor agents`
- THEN the check `skills-current` warns

Verify: `cargo nextest run --test acceptance -E 'test(=skills::skills_match_the_program)'`

### `skills:setup-skill-covers-the-whole-life` — The setup skill covers the whole life of the program

The skill `agents-bunker-setup` MUST hold a task for each of the first setup, a change of the configuration, a new tool file, a check of the agents, an update, a migration of the configuration, and an issue report.

#### Scenario: A new version with a new format

- GIVEN an update needs `config migrate`
- WHEN the user asks an agent to update the program
- THEN the agent shows the changes of the format, and changes the file only after a yes

Verify: reviewer confirms that the skill holds each task, and each task ends with a command that proves its result

### `skills:setup-skill-fits-each-kind-of-user` — The setup skill fits each kind of user

When a change touches a file that another tool generates, the skill `agents-bunker-setup` MUST propose the change in the source of that tool.

#### Scenario: A home folder from a configuration manager

- GIVEN `config.toml` is a link into a generated folder
- WHEN the user asks an agent to open a new path
- THEN the agent finds the source of the file and proposes the change there

Verify: reviewer confirms that a run of the skill on a host with plain files and one with generated files changes the right file on each

### `skills:setup-skill-researches-an-unknown-tool` — The setup skill writes a file for an unknown tool

When a project uses a tool that the catalog does not have, the skill `agents-bunker-setup` MUST read the documentation of the tool, ask the user, and write a user file only after a yes.

For the tools of the catalog, the skill reads `agents-bunker catalog list tools`, looks for their signs in the projects, and proposes the names under `tools`, or under `large_files` of the project for a tool of the kind `large-files`. It starts no git for this. Where no sign fits, it asks the user which tools the project uses. The signs are `.envrc` (`direnv`), `flake.nix`, `shell.nix`, or `default.nix` (`nix`), `uv.lock` (`uv`), `Cargo.toml` (`cargo`), `.pre-commit-config.yaml` or `prek.toml` (`prek`), `justfile`, `Justfile`, or `.justfile` (`just`), `.git/annex/` (`git-annex`), and `.dvc/` (`dvc`).

#### Scenario: A tool with no entry

- GIVEN a project uses a tool that no catalog file names
- WHEN the user asks an agent to set it up
- THEN the agent shows the paths and variables with the source of each, and writes `tools/<name>.toml` after a yes

Verify: reviewer confirms that a run of the skill for an unknown tool names its sources and waits for the yes, and that a run proposes the tools of the catalog by their signs

### `skills:setup-skill-checks-the-agents` — The setup skill checks each agent

The skill `agents-bunker-setup` MUST check the configuration of each configured agent, name each problem to the user, and correct it only after a yes.

For Claude Code, the skill also offers its sandbox as one step, with the settings of [the contract of the shipped files](./SPEC-shipped-files/interface-contract.md#the-sandbox-of-claude-code). It names the price in one sentence: a server that one command starts cannot be reached by the next command, so both go into one command. It also says that `glab`, and possibly other Go programs such as `jira` and `rclone`, do not work in the commands of Claude Code with this step. It first looks for entries that the user already has for these settings and under `sandbox.excludedCommands`, and names them. It offers the step only where `bwrap` and `socat` are there in a session, and names the missing one. It says that a second `--settings` removes the protection with no message, and asks if an alias or a tool of the user passes one. If so, after the yes, the settings go into those of that tool, with the real path of the login folder, and the skill says that they then count also where the tool starts Claude Code on the host. The default answer is no, and only after a yes, the skill writes the settings into the agent file `claude` of the user. Where the user already has this file, the skill shows the change of it and asks.

For Codex, before the login, the skill tells the user to run `codex --version`, and to update Codex where the version is below 0.180.0.

#### Scenario: An agent with its own sandbox

- GIVEN the configuration of an agent starts a sandbox that cannot run in the jail
- WHEN the user asks for a check
- THEN the skill names the setting and the reason, and proposes the change

#### Scenario: The sandbox of Claude Code with no answer

- GIVEN the settings of Claude Code hold an entry under `sandbox.excludedCommands`
- WHEN the skill offers the sandbox, and the user gives an empty answer
- THEN the skill named that entry and the price, the settings are as before, and no new agent file exists

Verify: reviewer confirms that a run of the skill finds a planted problem in the configuration of each shipped agent, and adds the sandbox of Claude Code only after a yes

### `skills:setup-skill-proposes-the-personal-values` — The setup skill proposes the settings for private values

When the user sets up the program, the skill `agents-bunker-setup` MUST ask where the private values of the user are, and propose a `!` line of `jail.show` for their paths and `jail.remove_env` for their variables.

The place, the form, and the tool that loads them are the choice of the user. For a value that the agent can see, the skill proposes `projects."<folder>".env`. The skill also looks in the projects folders for the folders `annex/creds`, in which git-annex keeps logins, and `annex/ssh`, which holds its open SSH connections, and reads no file in them. For `annex/ssh`, it first proposes `annex.sshcaching` set to `false` on the host. The other way, and the only one that it proposes for `annex/creds`, is the line `!**/.git/annex/ssh/` or `!**/.git/annex/creds/`, or the path of a folder that this line does not cover. The skill changes nothing before a yes.

#### Scenario: A shell that loads a key

- GIVEN the shell of the user loads `API_KEY` from a file in `~/private`, and `~/Projects/photos/.git/annex/creds` exists
- WHEN the user runs the skill and names that file
- THEN the skill proposes `!~/private/` and `!**/.git/annex/creds/` for `jail.show`, and `API_KEY` for `jail.remove_env`

Verify: reviewer confirms that the skill assumes no folder and no tool except `annex/creds` and `annex/ssh` of git-annex, reads no file in them, and says that a secret that the shell holds, and that the user did not list, reaches the agent

### `skills:setup-skill-names-the-host-conditions` — The setup skill names what a service needs from the host

When the user sets up a service with a condition on the host or on its server, the skill `agents-bunker-setup` MUST name that condition and how to meet it.

There are three conditions. A locked SSH key needs an ssh-agent at a fixed path, and that path in `SSH_AUTH_SOCK` of the systemd user manager before the gateway starts. A git server over SSH needs `AcceptEnv GIT_PROTOCOL` in its server configuration for the current git protocol. An upload to a storage service needs free disk space on the host for the whole file. The user documentation lists the same three. For an encrypted storage service, the skill also has a step for the backup of the encryption keys. It says that the stored files are lost without them.

At the first setup, the skill also asks the user which terminal they use. For kitty, tmux, and GNU screen, it asks for the values that `program:terminal-takes-no-input-from-the-jail` names and says which one is the way out. It changes none of them itself.

#### Scenario: A locked key

- GIVEN the user sets up a git server with a key that has a passphrase
- WHEN an agent follows the skill
- THEN the user learns that the gateway needs the ssh-agent at a fixed path, and gets the steps for it

Verify: reviewer confirms that the skill and the user documentation hold the three conditions, each with its steps, and the skill holds the step for the backup of the keys and the question on the terminal

### `skills:setup-skill-offers-a-git-practice` — The setup skill offers a git practice

The skill `agents-bunker-setup` MUST offer a git practice for Claude Code, Codex, and pi as an optional step, and add it to an agent only after a yes.

The practice lets an agent commit, amend, and rebase on its own branch. It has two parts. The first is the hook of the git safeguard, which saves work before a risky command, by `safeguard:agent-file-holds-the-hook-entry`. The skill gives the user each step that the entry needs, such as to trust the hook in Codex, also after each change of the entry. The second is a short text for the agent. It says how to list and restore a save, that the commits of the trunk and of a shared branch never change, and which form a force push has. The user documentation links the reasons for the practice in the repository exobrain-tech. The skill also shows each command rule of the agent that `agents-bunker safeguard commands` makes unnecessary, and proposes its removal.

The skill shows the exact change first, keeps each rule of the user, and names each one that contradicts the practice. A later run removes exactly what the skill added. At the end, the skill proves the hook with a risky command in a new, empty repository. The jail and the gateway enforce nothing of the practice, and work the same without it.

#### Scenario: A user with own git rules

- GIVEN the instructions of an agent hold a git rule of the user that contradicts the practice
- WHEN the user asks for the practice
- THEN the skill names the contradiction, shows the change, and changes nothing before a yes

#### Scenario: The user removes the practice

- GIVEN the skill added the practice to two agents
- WHEN the user asks the skill to remove it
- THEN the configuration of both agents is as it was before, and each rule of the user is still there

Verify: reviewer confirms that a run of the skill adds the practice to each of the three agents after a yes, proves the hook in each one, keeps the rules of the user, and removes exactly what it added

### `skills:use-skill-explains-a-refusal` — The use skill explains a refusal

When the jail or the gateway refuses an action, the skill `agents-bunker-use` MUST make the agent name the cause and the setting to the user, and try no other way to the same effect.

#### Scenario: A refused push

- GIVEN `push` is refused
- WHEN an agent with the skill tries to push
- THEN it reports the refusal, the setting, and the command for the user, and tries no API call that has the effect of a push

Verify: reviewer confirms that a session with the skill stops at a refused push and a missing path, and reports both

### `skills:skill-in-the-jail-only-proposes` — A skill in the jail only proposes

While an agent is in the jail, each skill MUST propose a change of the setup as text for the user.

#### Scenario: A missing path

- GIVEN a tool in the jail needs a folder that is not open
- WHEN the agent uses either skill
- THEN the user gets the exact lines and the file to change

Verify: reviewer confirms that both skills state this rule in their first section

### `skills:issue-report-needs-a-yes` — An issue report needs a yes

When a skill prepares an issue report, the skill MUST remove each secret, host name, and private path, show the whole text to the user, and send it only after a yes.

#### Scenario: A report with a private path

- GIVEN an error message holds the path of a private project
- WHEN the user asks for a report
- THEN the text that the user sees holds a neutral path, and nothing was sent before the yes

Verify: reviewer confirms that a run with a planted host name and path shows a text that holds neither

## Unenforced

| Rule                                              | Reviewer confirms                                                                                                                                                                                                |
| ------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `skills:setup-skill-covers-the-whole-life`        | The skill holds each task, and each task ends with a command that proves its result                                                                                                                              |
| `skills:setup-skill-fits-each-kind-of-user`       | A run of the skill on a host with plain files and one with generated files changes the right file on each                                                                                                        |
| `skills:setup-skill-researches-an-unknown-tool`   | A run of the skill for an unknown tool names its sources and waits for the yes, and a run proposes the tools of the catalog by their signs                                                                       |
| `skills:setup-skill-checks-the-agents`            | A run of the skill finds a planted problem in the configuration of each shipped agent, and adds the sandbox of Claude Code only after a yes                                                                      |
| `skills:setup-skill-proposes-the-personal-values` | The skill assumes no folder and no tool except `annex/creds` and `annex/ssh` of git-annex, reads no file in them, and says that a secret that the shell holds, and that the user did not list, reaches the agent |
| `skills:setup-skill-names-the-host-conditions`    | The skill and the user documentation hold the three conditions, each with its steps, and the skill holds the step for the backup of the keys and the question on the terminal                                    |
| `skills:setup-skill-offers-a-git-practice`        | A run of the skill adds the practice to each of the three agents after a yes, proves the hook in each one, keeps the rules of the user, and removes exactly what it added                                        |
| `skills:use-skill-explains-a-refusal`             | A session with the skill stops at a refused push and a missing path, and reports both                                                                                                                            |
| `skills:skill-in-the-jail-only-proposes`          | Both skills state this rule in their first section                                                                                                                                                               |
| `skills:issue-report-needs-a-yes`                 | A run with a planted host name and path shows a text that holds neither                                                                                                                                          |
