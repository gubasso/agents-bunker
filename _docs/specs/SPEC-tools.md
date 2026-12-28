# Tools Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`tools:listed-tool-opens-in-each-session` — A listed tool works in each session](#toolslisted-tool-opens-in-each-session--a-listed-tool-works-in-each-session)
  - [`tools:tool-file-activates-nothing` — A tool file activates nothing](#toolstool-file-activates-nothing--a-tool-file-activates-nothing)
  - [`tools:tools-are-proposed-from-the-projects` — The program proposes tools from the files of the projects](#toolstools-are-proposed-from-the-projects--the-program-proposes-tools-from-the-files-of-the-projects)
  - [`tools:large-files-tool-is-per-project` — Each project has its own large file tool](#toolslarge-files-tool-is-per-project--each-project-has-its-own-large-file-tool)
  - [`tools:no-large-files-tool-by-default` — No large file tool is set up by default](#toolsno-large-files-tool-by-default--no-large-file-tool-is-set-up-by-default)
  - [`tools:tool-can-add-to-the-host` — A tool file can add its part to the host](#toolstool-can-add-to-the-host--a-tool-file-can-add-its-part-to-the-host)

<!--TOC-->

## Purpose

What the program knows about the development tools and the large file tools of the user, as one tool file per tool in the catalog. A tool file opens what the tool needs in the jail. It never starts the tool. The fields of a tool file and the shipped files are in [the interface contract](./SPEC-tools/interface-contract.md).

## Requirements

### `tools:listed-tool-opens-in-each-session` — A listed tool works in each session

Where the configuration lists a tool under `tools`, the jail MUST open the paths, show the client files, and set the variables of its tool file in each session.

#### Scenario: The package cache of a tool

- GIVEN `tools` holds `uv`
- WHEN a session runs `uv sync` in a project
- THEN it uses the package cache of the host, and the next session finds the new packages there

Verify: `cargo nextest run --test acceptance -E 'test(=tools::listed_tool_opens_in_each_session)'`

### `tools:tool-file-activates-nothing` — A tool file activates nothing

The program MUST leave the start of each project environment to the tool of the user.

#### Scenario: A project with an environment file

- GIVEN `tools` holds `direnv`, and the project has an `.envrc`
- WHEN the user runs `agents-bunker run -- env` in that project
- THEN no variable of the `.envrc` is in the output

Verify: `cargo nextest run --test acceptance -E 'test(=tools::tool_file_activates_nothing)'`

### `tools:tools-are-proposed-from-the-projects` — The program proposes tools from the files of the projects

When the user runs `agents-bunker setup tools`, the program MUST name each shipped or user tool whose detection file is in a project, and print the lines to add to the configuration.

#### Scenario: Two projects

- GIVEN `~/Projects/a` holds `uv.lock` and `~/Projects/b` holds `.dvc/`
- WHEN the user runs `agents-bunker setup tools`
- THEN the output proposes `uv` for `a` and `dvc` for `b`, and no configuration file changed

Verify: `cargo nextest run --test acceptance -E 'test(=tools::tools_are_proposed_from_the_projects)'`

### `tools:large-files-tool-is-per-project` — Each project has its own large file tool

Where the configuration of a project names a tool and a storage service under `large_files`, the jail MUST set up that tool for that service in the sessions of that project only.

It gives the tool the address and the fixed login of the service where the tool reads them from a variable. The user adds the remote of the tool to the project, and the program changes no file of the project.

#### Scenario: Two projects, two tools

- GIVEN `~/Projects/photos` names `git-annex` and `~/Projects/model` names `dvc`, both with the service `nextcloud`
- WHEN a session in each project copies a file to the storage
- THEN each uses its own tool, both reach `nextcloud`, and neither session has the variables of the other tool

Verify: `cargo nextest run --test acceptance -E 'test(=tools::large_files_tool_is_per_project)'`

### `tools:no-large-files-tool-by-default` — No large file tool is set up by default

Where the configuration of a project names no large file tool, the program MUST set up none.

#### Scenario: A detected tool with no approval

- GIVEN a project has a `git-annex` branch, and the configuration does not name the project
- WHEN a session starts there
- THEN it has no storage variable, and `agents-bunker setup tools` proposes `git-annex`

Verify: `cargo nextest run --test acceptance -E 'test(=tools::no_large_files_tool_by_default)'`

### `tools:tool-can-add-to-the-host` — A tool file can add its part to the host

When the user runs `agents-bunker setup tool <name>`, the program MUST show the host files of that tool file and create or extend them only after a yes.

#### Scenario: A user of a configuration manager

- GIVEN the shell configuration of the user is a link to a generated file
- WHEN the user runs `agents-bunker setup tool <name> --yes`
- THEN the file is unchanged, and the output holds the text to add with its path

Verify: `cargo nextest run --test acceptance -E 'test(=tools::tool_can_add_to_the_host)'`
