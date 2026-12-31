# Catalog Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`catalog:every-entry-is-a-readable-file` — Every catalog entry is a readable file](#catalogevery-entry-is-a-readable-file--every-catalog-entry-is-a-readable-file)
  - [`catalog:nothing-is-on-by-default` — Nothing is on by default](#catalognothing-is-on-by-default--nothing-is-on-by-default)
  - [`catalog:user-file-replaces-the-shipped-one` — A user file replaces the shipped file of the same name](#cataloguser-file-replaces-the-shipped-one--a-user-file-replaces-the-shipped-file-of-the-same-name)
  - [`catalog:update-keeps-user-files` — An update keeps each user file](#catalogupdate-keeps-user-files--an-update-keeps-each-user-file)
  - [`catalog:new-entry-needs-no-new-program` — A new entry needs no new program](#catalognew-entry-needs-no-new-program--a-new-entry-needs-no-new-program)
  - [`catalog:list-shows-each-entry` — Catalog list shows each entry and its state](#cataloglist-shows-each-entry--catalog-list-shows-each-entry-and-its-state)
  - [`catalog:broken-entry-is-named` — A broken entry is named](#catalogbroken-entry-is-named--a-broken-entry-is-named)

<!--TOC-->

## Purpose

How the program ships its knowledge of services, tools, and agents as readable files, and how a user adds, replaces, or extends one. What a file of each kind says belongs to `SPEC-services.md`, `SPEC-tools.md`, and `SPEC-agents.md`. The commands and the common fields are in [the interface contract](./SPEC-catalog/interface-contract.md).

## Requirements

### `catalog:every-entry-is-a-readable-file` — Every catalog entry is a readable file

The program MUST hold each service, tool, and agent that it knows, and the credential list of the diagnosis, as one TOML file that `agents-bunker catalog view` prints.

#### Scenario: Read what a template allows

- GIVEN the user wants to know what the GitHub template does
- WHEN the user runs `agents-bunker catalog view services/github`
- THEN stdout holds the whole file, and a copy of it is a valid user file

Verify: `cargo nextest run --test acceptance -E 'test(=catalog::every_entry_is_a_readable_file)'`

### `catalog:nothing-is-on-by-default` — Nothing is on by default

Where the configuration names no service, tool, or agent, the program MUST open none of them, except the agent that the user starts.

#### Scenario: A first start

- GIVEN `config.toml` holds only `version = 1`
- WHEN the user runs `agents-bunker service list`
- THEN the list is empty, and in a second test, the gateway listens on no port

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=catalog::nothing_is_on_by_default) | test(=catalog::gateway_with_no_service_opens_no_port)'`

### `catalog:user-file-replaces-the-shipped-one` — A user file replaces the shipped file of the same name

Where the folder `services/`, `tools/`, `agents/`, or `checks/` of the configuration folder holds a file with the name of a shipped file, the program MUST use the user file as a whole.

An agent file that names itself in `extends` does not replace the shipped file. It adds to it, by `agents:agent-file-extends-another`.

#### Scenario: The user changes a rule

- GIVEN the user copied `services/github.toml` and removed one rule
- WHEN the user runs `agents-bunker service list`
- THEN the rules are those of the copy, and `agents-bunker config list` names the path of the copy as the source

Verify: `cargo nextest run --test acceptance -E 'test(=catalog::user_file_replaces_the_shipped_one)'`

### `catalog:update-keeps-user-files` — An update keeps each user file

When a new version of the program is installed, the program MUST leave each user file unchanged and in use.

The field `shipped_checksum`, which a copy keeps, says which shipped file the copy comes from. The program compares it with the file that it ships now, so a new version with the same file gives no warning.

#### Scenario: The shipped file moves on

- GIVEN a user file replaces `services/github.toml`, and a new version ships a changed one
- WHEN the user runs `agents-bunker doctor config`
- THEN the user file is in use, and the output says that the shipped file changed since the copy

Verify: `cargo nextest run --test acceptance -E 'test(=catalog::update_keeps_user_files)'`

### `catalog:new-entry-needs-no-new-program` — A new entry needs no new program

The program MUST accept a user file with a new name as a full service, tool, or agent.

#### Scenario: A forge with no shipped template

- GIVEN the user writes `services/forgejo.toml` with the fields of the contract
- WHEN the configuration enables it
- THEN `agents-bunker service list` shows it, and in a second test, the gateway serves it by its rules

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=catalog::new_entry_needs_no_new_program) | test(=catalog::new_service_is_served_by_its_rules)'`

### `catalog:list-shows-each-entry` — Catalog list shows each entry and its state

When the user runs `agents-bunker catalog list`, the program MUST print each entry with its kind, its name, its origin, and whether the configuration uses it. Where a user file has the name of a shipped file, the name shows one time, as the entry of the user.

#### Scenario: Shipped and user entries

- GIVEN the user has one file of their own
- WHEN the user runs `agents-bunker catalog list --json`
- THEN the entry of the user has the origin `user` and its path, and each other entry has the origin `shipped`

Verify: `cargo nextest run --test acceptance -E 'test(=catalog::list_shows_each_entry)'`

### `catalog:broken-entry-is-named` — A broken entry is named

If a catalog file in use or an agent file holds an error, then the program MUST reject the configuration and name the file and the line. An agent file counts also where it is not in use, because each one hides folders and login files in each session.

#### Scenario: A rule with no reason

- GIVEN line 9 of a user file starts a rule with no `reason`, and another rule names `delete` under `methods`
- WHEN the user runs `agents-bunker doctor config`, adds the `reason`, and runs the command again
- THEN both exit codes are 78. The first output names the file, line 9, and `reason`, and it says that more checks follow or also names the line of `delete`. The second one names the file and the line of `delete`, and says to write the method in capitals

#### Scenario: A broken agent file that no session uses

- GIVEN line 3 of the user file `agents/foo.toml` holds an unknown key, and neither the configuration nor the command names `foo`
- WHEN the user runs `agents-bunker run -- true`
- THEN the exit code is 78, and stderr names the file, line 3, and the key

#### Scenario: Host names with no socket

- GIVEN the configuration enables the service of a user file that lists `api.example.com` under `hosts` and has no `socket`
- WHEN the user runs `agents-bunker doctor config`, then again with `socket = false` in the file, and then with `socket = true`
- THEN the first two exit codes are 78, and each output names the file and the line of `hosts`, and says that `hosts` counts only with a socket. The third exit code is 0

#### Scenario: A pattern with two projects

- GIVEN a rule of a user file that the configuration uses has the `path` `/projects/{project}/links/{project}`
- WHEN the user runs `agents-bunker doctor config`, and again with `/projects/{project}/links/*` in its place
- THEN the first exit code is 78, and the output names the file and the line of `path`, and says that `{project}` can stand only one time in a pattern. The second exit code is 0

#### Scenario: A write that needs no listed project

- GIVEN a user file that the configuration uses has no `projects`, and its action `write` has `listed_only = false`
- WHEN the user runs `agents-bunker doctor config`, and again after each of three changes to the file: first with `projects = false` added, then with `listed_only = true` in place of `false`, and then with no `listed_only`
- THEN the first exit code is 78, and the output names the file, the line of `listed_only`, and the action `write`. It says that the way out is `listed_only = true`, or `projects = false` for a service with no projects. The second exit code is 0. The third one is 78, and the output names the same three, and says that `listed_only` counts only in a service with projects. The fourth one is 78, and the output names the file, the line of the action `write`, and the missing `listed_only`

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=catalog::broken_entry_is_named) | test(=catalog::hosts_with_no_socket_is_an_error) | test(=catalog::pattern_with_two_projects_is_an_error) | test(=catalog::broken_agent_file_stops_each_command) | test(=catalog::write_that_needs_no_listed_project_is_an_error)'`
