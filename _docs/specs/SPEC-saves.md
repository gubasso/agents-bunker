# Saves Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`saves:lists-name-only-what-a-save-leaves-out` — A save holds everything that no list names](#saveslists-name-only-what-a-save-leaves-out--a-save-holds-everything-that-no-list-names)
  - [`saves:hidden-file-is-in-no-save` — A file that the jail hides is in no save](#saveshidden-file-is-in-no-save--a-file-that-the-jail-hides-is-in-no-save)
  - [`saves:saves-live-outside-the-repository` — The saves live outside the repository](#savessaves-live-outside-the-repository--the-saves-live-outside-the-repository)
  - [`saves:same-state-is-saved-once` — The same state is saved once](#savessame-state-is-saved-once--the-same-state-is-saved-once)
  - [`saves:program-deletes-no-save` — The program deletes no save](#savesprogram-deletes-no-save--the-program-deletes-no-save)
  - [`saves:saves-can-be-found-and-restored` — A save can be found and restored](#savessaves-can-be-found-and-restored--a-save-can-be-found-and-restored)
  - [`saves:saves-are-open-and-tokens-are-closed` — A session reaches the saves and no token](#savessaves-are-open-and-tokens-are-closed--a-session-reaches-the-saves-and-no-token)
  - [`saves:saves-are-not-trusted` — The program trusts neither the saves nor the repository](#savessaves-are-not-trusted--the-program-trusts-neither-the-saves-nor-the-repository)

<!--TOC-->

## Purpose

What a save of the git safeguard holds, where it lives, who can read it, and how it comes back. When the program makes a save belongs to `SPEC-safeguard.md`. The commands and the formats are in [the contract of the safeguard](./SPEC-safeguard/interface-contract.md).

## Requirements

### `saves:lists-name-only-what-a-save-leaves-out` — A save holds everything that no list names

The save MUST hold each tracked file and each new file, except the new files that one of three lists names.

Each list has the syntax of `.gitignore`. The first is the shipped file `checks/unsaved-files`. The second is the ignore files of the project, and the third is `save-ignore` of the user in the configuration folder. The first two exclude on their own. A `!` line of the project brings back only what the project excludes. A line of the user wins over both. So a repository can never bring a secret into a save, and the user can.

A secret in a new file with an ordinary name is in the save. The user documentation states this limit.

#### Scenario: An environment file

- GIVEN a project with the new files `notes.txt`, `.env`, and `.env.example`, and no ignore file
- WHEN the hook makes a save
- THEN the save holds `notes.txt` and `.env.example`, and not `.env`

#### Scenario: A project that asks for its secret

- GIVEN the `.gitignore` of a project holds `!.env.local`, and the project has a new file `.env.local`
- WHEN the hook makes a save, then the user writes `!.env.local` into `save-ignore`, and the hook makes another one
- THEN only the second save holds `.env.local`

Verify: `cargo nextest run --test acceptance -E 'test(=saves::lists_name_only_what_a_save_leaves_out)'`

### `saves:hidden-file-is-in-no-save` — A file that the jail hides is in no save

The program MUST keep each file that the configuration or a catalog file hides in the jail out of each save, tracked or not, and no list brings one back.

Each session can read each save, so this also holds for a save on the host. A commit in `saves/` can hold an earlier version of such a file, because each session can read the commits of that repository anyway. A symbolic link is saved as a link, never as the file behind it.

#### Scenario: A hidden tracked file

- GIVEN `jail.hidden` names `~/Projects/foo/keys.json`, which git tracks, and the file has a change
- WHEN an agent on the host passes `git status` and `git reset --hard`, and the same two again after the user committed the file
- THEN the exit codes are 0, 2, 0, and 0, stderr names `keys.json`, and no save lists the file

Verify: `cargo nextest run --test acceptance -E 'test(=saves::hidden_file_is_in_no_save)'`

### `saves:saves-live-outside-the-repository` — The saves live outside the repository

The program MUST keep the saves of a repository in a folder of its own below `$XDG_STATE_HOME/agents-bunker/`, with its own copy of each object, and write nothing into the repository.

The real path of the git folder names the folder of the saves, so linked worktrees share it, and two projects with one name do not. A value that an agent can write, such as the address of a remote, names nothing.

#### Scenario: The repository is gone

- GIVEN a save of a repository, whose commit was amended after it
- WHEN `git gc --prune=now` runs in the repository, and then its git folder is deleted
- THEN `agents-bunker safeguard restore` gives each file of the save back into a new repository at the same path

#### Scenario: Two projects with one name

- GIVEN `~/Projects/a/foo` and `~/Projects/b/foo` have the same remote
- WHEN the hook makes a save in each
- THEN `agents-bunker safeguard list` in one shows only its own save

Verify: `cargo nextest run --test acceptance -E 'test(=saves::saves_live_outside_the_repository)'`

### `saves:same-state-is-saved-once` — The same state is saved once

Where the last save of a repository holds the same state, the program MUST make no new save. A content that two saves share is stored once.

#### Scenario: Two commands with no change between them

- GIVEN a save before `git rebase origin/main` that changed nothing
- WHEN the hook saves again before `git rebase --abort`
- THEN `agents-bunker safeguard list` shows one save

Verify: `cargo nextest run --test acceptance -E 'test(=saves::same_state_is_saved_once)'`

### `saves:program-deletes-no-save` — The program deletes no save

The program MUST delete no save, and set no limit of age or size. No later command of git or of the program removes the content of a save. `setup --remove` leaves the saves too. The user documentation says where they are, that they only grow, and how to delete those of one repository or all of them by hand.

#### Scenario: An old save

- GIVEN a save of last year, and 100 later ones
- WHEN the hook makes one more
- THEN the old save still gives each of its files back

Verify: `cargo nextest run --test acceptance -E 'test(=saves::program_deletes_no_save)'`

### `saves:saves-can-be-found-and-restored` — A save can be found and restored

The program MUST list the saves of the current repository, show the content of one, and restore a file, a staged version, a stash entry, a branch, or a tag from it.

Before a restore writes into a worktree, it makes a save. It writes only inside the current worktree and never into a git folder, and it replaces no branch and no tag that names another commit. With `--of <path>`, each of the three commands reads the saves of a repository that was at that path. So the saves of a moved repository stay in reach. `list --all` names each path that has saves.

#### Scenario: A lost file

- GIVEN a save before `git reset --hard`, and a later change of the same file
- WHEN an agent runs `agents-bunker safeguard restore <id> src/a.rs`
- THEN the file has the content of the save, and a new save holds the later change

#### Scenario: A moved repository

- GIVEN `~/Projects/foo` has a save, and the user moved it to `~/Projects/bar`
- WHEN the user runs `agents-bunker safeguard list --of ~/Projects/foo` in `bar`
- THEN the output holds the save

Verify: `cargo nextest run --test acceptance -E 'test(=saves::saves_can_be_found_and_restored)'`

### `saves:saves-are-open-and-tokens-are-closed` — A session reaches the saves and no token

The jail MUST show `saves/` writable in each session, and nothing else of `$XDG_STATE_HOME/agents-bunker/`.

The program creates the folder with mode 0700 before the start. So a session can save in each repository that it can write, also in a new one.

On the host, a save goes to `saves/` only where each session can read the whole repository anyway. The real path of the worktree, of each git folder, and of each folder from which git reads objects is then inside `jail.projects`, and no list hides one of them. Each other save goes to `private-saves/` beside it, which no session sees. Without a configuration, each save goes there. On the host, `list`, `show`, and `restore` read both folders.

A session can read and delete the saves of other projects. After the user hides a file or takes a folder out of `jail.projects`, a session can still read the earlier saves. The user documentation states both risks, and says to delete the saves of that repository then.

#### Scenario: A folder that does not exist yet

- GIVEN a service has a stored token, and `saves/` does not exist
- WHEN a session starts, makes a save, creates the link `saves/x` to `../tokens`, and reads the folder above and the link
- THEN the save is on the host, and both reads show no token

#### Scenario: A private repository

- GIVEN `jail.projects` holds `~/Projects`, and an agent on the host works in the repository `~/diary`
- WHEN the hook makes a save there, and then a session lists and reads everything below `$XDG_STATE_HOME/agents-bunker/`
- THEN the session finds nothing of `~/diary`, and `agents-bunker safeguard list` in `~/diary` on the host shows the save

#### Scenario: A project that names a private folder

- GIVEN a session made `~/Projects/foo/x` with a `.git/config` whose `core.worktree` names `~/diary`, and changed the `.git` file of a worktree so that it names the git folder of `~/diary`
- WHEN the hook makes a save on the host in each of the two, and then a session reads everything below `$XDG_STATE_HOME/agents-bunker/`
- THEN the session finds nothing of `~/diary`

Verify: `cargo nextest run --test acceptance -E 'test(=saves::saves_are_open_and_tokens_are_closed)'`

### `saves:saves-are-not-trusted` — The program trusts neither the saves nor the repository

While the program makes, reads, or restores a save, it MUST start no command that a file in the saves or in the repository names, and follow no link in the saves.

Examples are `core.fsmonitor`, a filter, and a hook. A save holds the bytes of each file as they are. A session in the jail can write into the saves, and without this rule a changed git configuration there would run a command on the host. The git command of the agent can still start a command that the repository names. The user documentation states this limit.

#### Scenario: A planted configuration

- GIVEN a session wrote a command for `core.fsmonitor` and a hook into the folder of a save, and replaced the folder of another repository with a link to `~/private`
- WHEN the hook runs on the host in both repositories, and the user lists and restores
- THEN the planted command did not run, and nothing in `~/private` changed

#### Scenario: A repository that names commands

- GIVEN the configuration of a repository names a command for `core.fsmonitor` and a filter, and its attributes use the filter
- WHEN an agent passes `git reset --hard`, and the hook makes a save
- THEN neither command ran, and the save holds the bytes of each file

Verify: `cargo nextest run --test acceptance -E 'test(=saves::saves_are_not_trusted)'`
