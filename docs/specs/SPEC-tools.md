# Tools Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`tools:listed-tool-opens-in-each-session` — A listed tool works in each session](#toolslisted-tool-opens-in-each-session--a-listed-tool-works-in-each-session)
  - [`tools:tool-file-activates-nothing` — A tool file activates nothing](#toolstool-file-activates-nothing--a-tool-file-activates-nothing)
  - [`tools:large-files-tool-is-per-project` — Each project has its own large file tool](#toolslarge-files-tool-is-per-project--each-project-has-its-own-large-file-tool)
  - [`tools:no-large-files-tool-by-default` — No large file tool is set up by default](#toolsno-large-files-tool-by-default--no-large-file-tool-is-set-up-by-default)

<!--TOC-->

## Purpose

What the program knows about the development tools and the large file tools of the user, as one tool file per tool in the catalog. A tool file opens what the tool needs in the jail. It never starts the tool. The fields of a tool file and the shipped files are in [the interface contract](./SPEC-tools/interface-contract.md).

## Requirements

### `tools:listed-tool-opens-in-each-session` — A listed tool works in each session

Where the configuration lists a tool under `tools`, the jail MUST open the paths, show the client files, and set the variables of its tool file in each session. The user documentation lists the names of the shipped tool files. It says that a line of `jail.show` or `jail.write` opens the login file of a tool, and that each session can then read that login.

#### Scenario: The package cache of a tool

- GIVEN `tools` holds `uv`, and `XDG_CACHE_HOME` is unset
- WHEN a session runs `uv sync` in a project
- THEN it uses the package cache of the sessions, the next session finds the new packages there, and the package cache of the host is unchanged

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=tools::listed_tool_opens_in_each_session) | test(=tools::package_cache_of_uv_belongs_to_the_sessions)'`

### `tools:tool-file-activates-nothing` — A tool file activates nothing

The program MUST leave the start of each project environment to the tool of the user.

#### Scenario: A project with an environment file

- GIVEN `tools` holds `direnv`, and the project has an `.envrc`
- WHEN the user runs `agents-bunker run -- env` in that project
- THEN no variable of the `.envrc` is in the output

Verify: `cargo nextest run --test acceptance -E 'test(=tools::tool_file_activates_nothing)'`

### `tools:large-files-tool-is-per-project` — Each project has its own large file tool

Where the configuration of a project names a tool and a storage service under `large_files`, the jail MUST set up that tool for that service in the sessions of that project only.

It gives the tool the address and the fixed login of the service where the tool reads them from a variable. The user adds the remote of the tool to the project, and the program changes no file of the project.

#### Scenario: Two projects, two tools

- GIVEN `~/Projects/photos` names `git-annex` and `~/Projects/model` names `foo`, a large file tool with a tool file of the user, both with the service `nextcloud`
- WHEN a session in each project copies a file to the storage
- THEN each uses its own tool, both reach `nextcloud`, and neither session has the variables of the other tool

Verify: `cargo nextest run --test acceptance -E 'test(=tools::large_files_tool_is_per_project)'`

### `tools:no-large-files-tool-by-default` — No large file tool is set up by default

Where the configuration of a project names no large file tool, the program MUST set up none.

#### Scenario: A large file tool that the user did not name

- GIVEN a project has a `git-annex` branch, and the configuration does not name the project
- WHEN a session starts there
- THEN it has no storage variable

Verify: `cargo nextest run --test acceptance -E 'test(=tools::no_large_files_tool_by_default)'`
