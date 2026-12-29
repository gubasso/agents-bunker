# Personal Values Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`personal-values:visible-values-are-in-the-configuration` — A value that the agent can see is in the configuration](#personal-valuesvisible-values-are-in-the-configuration--a-value-that-the-agent-can-see-is-in-the-configuration)
  - [`personal-values:secret-values-are-in-one-folder` — A secret value is in the folder of the user](#personal-valuessecret-values-are-in-one-folder--a-secret-value-is-in-the-folder-of-the-user)
  - [`personal-values:path-command-names-the-file` — A command names the secret file of a project](#personal-valuespath-command-names-the-file--a-command-names-the-secret-file-of-a-project)
  - [`personal-values:file-name-comes-from-the-origin` — The file name comes from the address of the origin](#personal-valuesfile-name-comes-from-the-origin--the-file-name-comes-from-the-address-of-the-origin)
  - [`personal-values:file-name-without-an-origin` — A repository with no origin takes the path of its checkout](#personal-valuesfile-name-without-an-origin--a-repository-with-no-origin-takes-the-path-of-its-checkout)
  - [`personal-values:worktrees-share-one-file` — All worktrees share one file](#personal-valuesworktrees-share-one-file--all-worktrees-share-one-file)
  - [`personal-values:outside-a-repository-is-an-error` — Outside a repository there is no file](#personal-valuesoutside-a-repository-is-an-error--outside-a-repository-there-is-no-file)
  - [`personal-values:any-tool-can-load-the-file` — Any tool can load the secret file](#personal-valuesany-tool-can-load-the-file--any-tool-can-load-the-secret-file)
  - [`personal-values:secret-names-are-removed` — A secret of the shell does not enter the jail](#personal-valuessecret-names-are-removed--a-secret-of-the-shell-does-not-enter-the-jail)

<!--TOC-->

## Purpose

Values of one user for one project, such as the address of a test server or a private key, which are not in the repository. The program gives the agent the values that it can see, and helps the user to keep the secret ones apart. The keys, the command, and the file name are in [the interface contract](./SPEC-personal-values/interface-contract.md).

## Requirements

### `personal-values:visible-values-are-in-the-configuration` — A value that the agent can see is in the configuration

Where `projects."<folder>".env` sets a variable, the jail MUST give it to each session of that project, its linked worktrees included.

#### Scenario: A session in a worktree

- GIVEN `projects."~/Projects/foo".env` sets `TEST_SERVER`
- WHEN a session starts in the linked worktree `~/Projects/foo@fix`
- THEN `TEST_SERVER` is set

Verify: `cargo nextest run --test acceptance -E 'test(=personal_values::visible_values_are_in_the_configuration)'`

### `personal-values:secret-values-are-in-one-folder` — A secret value is in the folder of the user

The jail MUST hide the folder that `personal_values.folder` names, which is `~/.config/project-env` by default.

#### Scenario: The agent looks for a secret

- GIVEN `~/.config/project-env/github.com/acme/foo.env` holds a password
- WHEN a command in the jail lists `~/.config/project-env`
- THEN the folder is absent, and no variable of the session holds the password

Verify: `cargo nextest run --test acceptance -E 'test(=personal_values::secret_values_are_in_one_folder)'`

### `personal-values:path-command-names-the-file` — A command names the secret file of a project

When the user runs `agents-bunker project secrets-path [folder]`, the program MUST print the absolute path of the secret file of that project, and read no file of the folder.

#### Scenario: A script loads the file

- GIVEN the current folder is a clone of `acme/foo`, and its secret file does not exist yet
- WHEN the user runs `agents-bunker project secrets-path`
- THEN stdout is the one line `<folder>/github.com/acme/foo.env`, and the exit code is 0

Verify: `cargo nextest run --test acceptance -E 'test(=personal_values::path_command_names_the_file)'`

### `personal-values:file-name-comes-from-the-origin` — The file name comes from the address of the origin

Where the repository has a remote `origin` on a server, the program MUST name the file `<host>/<path>.env`, from the address in the repository, with the host in lowercase and without the scheme, the user, the port, and `.git`.

The program reads the address before any address rule of git applies to it.

#### Scenario: The same project in several forms

- GIVEN four clones have the origins `git@gitlab.com:a/b/c.git`, `ssh://git@GitLab.com:22/a/b/c.git`, `https://user@gitlab.com/a/b/c`, and `http://gitlab.com/a/b/c.git`
- WHEN the user runs the command in each one
- THEN each path ends in `gitlab.com/a/b/c.env`

Verify: `cargo nextest run --test acceptance -E 'test(=personal_values::file_name_comes_from_the_origin)'`

### `personal-values:file-name-without-an-origin` — A repository with no origin takes the path of its checkout

Where the repository has no `origin` on a server, the program MUST name the file `local/<path>.env`, from the path of the main checkout under the home folder.

If that checkout is outside the home folder, then the path is the absolute one without its first slash, under `local/root/`.

#### Scenario: A local repository

- GIVEN `~/Projects/notes` is a repository with no remote
- WHEN the user runs the command there
- THEN the path ends in `local/Projects/notes.env`

Verify: `cargo nextest run --test acceptance -E 'test(=personal_values::file_name_without_an_origin)'`

### `personal-values:worktrees-share-one-file` — All worktrees share one file

The program MUST print the same path for the main checkout and for each linked worktree of a repository.

A repository with no `origin` for which git names no main checkout is an exception, such as one with a separate git folder.

#### Scenario: Two worktrees

- GIVEN `foo` has the linked worktree `foo@fix`
- WHEN the user runs the command in both
- THEN both paths are equal

Verify: `cargo nextest run --test acceptance -E 'test(=personal_values::worktrees_share_one_file)'`

### `personal-values:outside-a-repository-is-an-error` — Outside a repository there is no file

If the folder is not in a git repository, then `agents-bunker project secrets-path` MUST exit with 64 and print nothing on stdout.

#### Scenario: A folder of notes

- GIVEN `/tmp/x` is not in a repository
- WHEN the user runs `agents-bunker project secrets-path /tmp/x`
- THEN stdout is empty, and the exit code is 64

Verify: `cargo nextest run --test acceptance -E 'test(=personal_values::outside_a_repository_is_an_error)'`

### `personal-values:any-tool-can-load-the-file` — Any tool can load the secret file

The program MUST leave the loading of a secret file in the shell of the user to a tool of the user.

#### Scenario: A user with no environment tool

- GIVEN no tool file adds a part to the host
- WHEN the user runs a command with the variables of the file that `agents-bunker project secrets-path` names
- THEN the command has the values, and no other file was needed

Verify: `cargo nextest run --test acceptance -E 'test(=personal_values::any_tool_can_load_the_file)'`

### `personal-values:secret-names-are-removed` — A secret of the shell does not enter the jail

When a session starts, the jail MUST remove each variable that a file in the folder of the secret values names, whatever its value is.

The files of all projects count, because an agent can change the `origin` that names the file of its project. So a variable that is secret in one project is removed in each project, unless the configuration sets it there. The user documentation says so. `agents-bunker run` reads the names on the host before the jail starts. If it cannot read a file, then the start stops with exit code 70.

#### Scenario: A shell that already loaded the secret

- GIVEN the secret file of `foo` names `API_KEY`, and the shell of the user loaded it
- WHEN the user runs `agents-bunker run -- env` in `~/Projects/foo`
- THEN no line of the output starts with `API_KEY=`

#### Scenario: A changed origin

- GIVEN the same shell, and an agent changed the `origin` of `foo` to another address
- WHEN the user runs `agents-bunker run -- env` in `~/Projects/foo`
- THEN no line of the output starts with `API_KEY=`

Verify: `cargo nextest run --test acceptance -E 'test(=personal_values::secret_names_are_removed)'`
