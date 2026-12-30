# Saves Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`saves:saves-live-outside-the-repository` — The saves live outside the repository](#savessaves-live-outside-the-repository--the-saves-live-outside-the-repository)
  - [`saves:same-state-is-saved-once` — The same state is saved once](#savessame-state-is-saved-once--the-same-state-is-saved-once)
  - [`saves:program-deletes-no-save` — The program deletes no save](#savesprogram-deletes-no-save--the-program-deletes-no-save)
  - [`saves:saves-can-be-found-and-restored` — A save can be found and restored](#savessaves-can-be-found-and-restored--a-save-can-be-found-and-restored)
  - [`saves:saves-are-open-and-tokens-are-closed` — Each side has its own saves](#savessaves-are-open-and-tokens-are-closed--each-side-has-its-own-saves)

<!--TOC-->

## Purpose

Where a save of the git safeguard lives, who can read it, and how it comes back. What a save holds and when the program makes one belong to `SPEC-safeguard.md`. The commands and the formats are in [the contract of the safeguard](./SPEC-safeguard/interface-contract.md).

## Requirements

### `saves:saves-live-outside-the-repository` — The saves live outside the repository

The program MUST keep the saves of a repository in a folder of its own below `$XDG_STATE_HOME/agents-bunker/`, with its own copy of each object.

A save changes no file, no branch, and no staged version of the repository. The real path of the git folder names the folder of the saves, so linked worktrees share it, and two projects with one name do not.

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

Where the last save of a repository holds the same state, the program MUST make no new save.

#### Scenario: Two commands with no change between them

- GIVEN a save before `git rebase origin/main` that changed nothing
- WHEN the hook saves again before `git rebase --abort`
- THEN `agents-bunker safeguard list` shows one save

Verify: `cargo nextest run --test acceptance -E 'test(=saves::same_state_is_saved_once)'`

### `saves:program-deletes-no-save` — The program deletes no save

The program MUST delete no save, and set no limit of age or size.

No later command of git or of the program removes the content of a save, and `setup --remove` leaves the saves too. The user documentation says where they are, that they only grow, and how to delete those of one repository or all of them by hand.

#### Scenario: An old save

- GIVEN a save of last year, and 100 later ones
- WHEN the hook makes one more
- THEN the old save still gives each of its files back

Verify: `cargo nextest run --test acceptance -E 'test(=saves::program_deletes_no_save)'`

### `saves:saves-can-be-found-and-restored` — A save can be found and restored

The program MUST list the saves of the current repository, show the content of one, and restore a file, a stash entry, a branch, or a tag from it.

Before a restore writes into a worktree, it makes a save. It writes only inside the current worktree and through no link, and it deletes no file. It runs no filter, and it leaves a file that already has the state of the save. The user documentation says that an unchanged large file can come back as its pointer, which is the short text that git holds for it. It names `git lfs checkout` for Git LFS and `git annex fix` for git-annex, which bring the content back. It replaces no branch and no tag that names another commit. It fails where `core.worktree` makes git name another folder than the nearest one, at or above the current one, that holds a `.git`. Otherwise a session can send a restore on the host into the home folder.

With `--of <path>`, each of the three commands reads the saves of a repository that was at that path, so the saves of a moved repository stay in reach. `list --all` names each path that has saves.

#### Scenario: A lost file

- GIVEN a save before `git reset --hard`, and a later change of the same file
- WHEN an agent runs `agents-bunker safeguard restore <id> src/a.rs`
- THEN the file has the content of the save, and a new save holds the later change

#### Scenario: A setting that names another folder

- GIVEN a save of `~/Projects/foo` on the host, and later `core.worktree` of `foo` names `~`, and its `.git` holds no `commondir`
- WHEN the user restores the save in `foo`
- THEN the restore fails and names `core.worktree`, and nothing in `~` changed

#### Scenario: A moved repository

- GIVEN `~/Projects/foo` has a save, and the user moved it to `~/Projects/bar`
- WHEN the user runs `agents-bunker safeguard list --of ~/Projects/foo` in `bar`
- THEN the output holds the save

Verify: `cargo nextest run --test acceptance -E 'test(=saves::saves_can_be_found_and_restored)'`

### `saves:saves-are-open-and-tokens-are-closed` — Each side has its own saves

The program MUST keep each save of a session in `saves/`, which the jail shows writable, and each save of the host in `saves-unjailed/`, which the jail never shows.

The jail shows nothing else of `$XDG_STATE_HOME/agents-bunker/`. Before each start, the program creates `$XDG_STATE_HOME/agents-bunker/` and both folders with mode 0700. Where it cannot, for example because a link on the way leads to nothing, the start stops by `jail:failed-start-runs-nothing`, and stderr names the path. The program does not create the target of such a link. On the host, the program never opens `saves/`, because a session can write there. `list`, `show`, and `restore` read only the saves of the side where they run. On the host, `list` without `--json` also prints `agents-bunker run -- agents-bunker safeguard list`, which shows the saves of the sessions.

A session can read, change, and delete the saves of other sessions. A save of the host can hold a tracked file that the jail hides. The user documentation states both.

#### Scenario: A folder that does not exist yet, below a protected one

- GIVEN a service has a stored token, `saves/` does not exist, `jail.write` holds `~/.local/`, and `jail.protected` holds `~/.local/state/` and `~/.local/share/`
- WHEN a session of Codex starts, makes a save, writes one file into `$CODEX_HOME` and one into `~/.local/share`, and reads everything below `$XDG_STATE_HOME/agents-bunker/`
- THEN the save and the first file are on the host, the second write fails, and the read shows no token

#### Scenario: A home folder that a session writes

- GIVEN `jail.write` holds `~/`, which holds `~/.gitconfig` and `~/.config/git`, and `~/.local/state` does not exist
- WHEN the user starts a session, a command renames `~/.local`, the host then stores a token, and a command reads everything below `~/.local`
- THEN the session starts, the rename fails, and the read shows no token

#### Scenario: A state folder behind a link to nothing

- GIVEN `~/.local/state` is a link to a folder that does not exist
- WHEN the user runs `agents-bunker run -- true`
- THEN the exit code is 70, stderr names `~/.local/state`, no command ran, and the target of the link still does not exist

#### Scenario: A save on each side

- GIVEN an agent on the host and one in a session each made a save in `~/Projects/foo`
- WHEN the user runs `agents-bunker safeguard list` there on the host, and then `agents-bunker run -- agents-bunker safeguard list`
- THEN the first shows only the save of the host and the second command, and the second shows only the save of the session

Verify: `cargo nextest run --test acceptance -E 'test(=saves::saves_are_open_and_tokens_are_closed)'`
