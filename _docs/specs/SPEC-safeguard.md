# Safeguard Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`safeguard:hook-gives-one-of-three-answers` — The hook gives one of three answers](#safeguardhook-gives-one-of-three-answers--the-hook-gives-one-of-three-answers)
  - [`safeguard:work-is-saved-before-the-command` — The work is saved before the command runs](#safeguardwork-is-saved-before-the-command--the-work-is-saved-before-the-command-runs)
  - [`safeguard:unsaved-secret-stops-the-command` — A command that deletes an unsaved secret is refused](#safeguardunsaved-secret-stops-the-command--a-command-that-deletes-an-unsaved-secret-is-refused)
  - [`safeguard:failed-save-refuses-the-command` — A failed save refuses the command](#safeguardfailed-save-refuses-the-command--a-failed-save-refuses-the-command)
  - [`safeguard:broken-hook-lets-git-go-on` — A broken hook stops no command](#safeguardbroken-hook-lets-git-go-on--a-broken-hook-stops-no-command)
  - [`safeguard:lost-for-good-is-refused` — A command that no save covers is refused](#safeguardlost-for-good-is-refused--a-command-that-no-save-covers-is-refused)
  - [`safeguard:rebase-workflow-passes` — The whole rebase workflow passes](#safeguardrebase-workflow-passes--the-whole-rebase-workflow-passes)
  - [`safeguard:force-push-has-one-safe-form` — A force push has one safe form](#safeguardforce-push-has-one-safe-form--a-force-push-has-one-safe-form)
  - [`safeguard:agent-file-holds-the-hook-entry` — The agent file holds the entry of the hook](#safeguardagent-file-holds-the-hook-entry--the-agent-file-holds-the-entry-of-the-hook)

<!--TOC-->

## Purpose

An optional helper that saves the work of a repository before an agent runs a git command that can lose it, and gives the work back. It works with and without the jail. It helps against a mistake and is no security boundary. What a save holds, where it lives, and how it comes back belong to `SPEC-saves.md`. The commands, the list of git commands, and the facts about each agent are in [the interface contract](./SPEC-safeguard/interface-contract.md).

## Requirements

### `safeguard:hook-gives-one-of-three-answers` — The hook gives one of three answers

When an agent passes the text of a shell command to `agents-bunker safeguard hook`, the program MUST let it run, save the work and let it run, or refuse it, by the [list of the contract](./SPEC-safeguard/interface-contract.md#git-commands).

The hook reads each git command in the text. The strictest answer wins, and a refusal saves nothing. The hook never runs the command itself. It needs no configuration, no jail, and no gateway. Where the text names `git` and the hook cannot tell the git command, or the list does not name it, the hook saves the work and lets the command run. Examples are an alias, a variable, and `sh -c`. A failed save then stops nothing. A text without the word `git` runs with no save. `agents-bunker safeguard commands` prints the list, which is the only one in the program.

#### Scenario: Three commands

- GIVEN a repository with a changed file, and a user with no configuration of the program
- WHEN an agent passes `git status`, then `cd src && git -C .. reset --hard`, and then `git reflog expire --expire=now --all`
- THEN the exit codes are 0, 0, and 2, and only the second made a save

#### Scenario: A command that the hook cannot read

- GIVEN `git nuke` is an alias of the user for `reset --hard`
- WHEN an agent passes `git nuke`
- THEN the exit code is 0, and a save holds the changed file

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::hook_gives_one_of_three_answers)'`

### `safeguard:work-is-saved-before-the-command` — The work is saved before the command runs

When the answer is to save, the hook MUST finish a save of each worktree and repository that the command names before it exits with 0.

A save holds the tracked files as they are, the staged version of each file that differs, the new files, each stash entry, each tag, and the tip of each branch and of `HEAD`. A new file is one that git does not follow yet. Where the index holds a conflict, the save holds the files and no staged version, and does not fail for it. Work inside a submodule is not in the save of the outer repository, so the hook refuses the commands that throw it away. A command inside the submodule saves the submodule. The user documentation states this limit.

#### Scenario: Each way to lose work

- GIVEN a repository with a changed file, another staged version of it, a new file, a stash entry, and a branch that is not merged
- WHEN the hook saves before `git reset --hard`, `git clean -fd`, `git stash drop`, and `git branch -D <branch>`, and each command then runs
- THEN each of the five is back, with the same content, after `agents-bunker safeguard restore`

#### Scenario: Another worktree

- GIVEN a linked worktree with a changed file and a new file, and an agent in the main checkout
- WHEN it passes `git worktree remove --force ../foo@fix`
- THEN the save holds both files of `foo@fix`

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::work_is_saved_before_the_command)'`

### `safeguard:unsaved-secret-stops-the-command` — A command that deletes an unsaved secret is refused

If `git clean` or `git worktree remove` would delete a file that the save leaves out as a secret or as hidden, then the hook MUST refuse the command and name each such file.

A tracked file that is hidden and has a change stops each command with the answer `save`. A secret is a file that the part `secrets` of `checks/unsaved-files` names. An ignored file counts too, also inside an ignored folder. For each other ignored or generated file, the command runs, and the user documentation states this limit. It also states that a switch to another branch can overwrite an ignored file.

#### Scenario: An environment file in the way

- GIVEN a linked worktree whose only extra files are `build/.env` and `build/a.o`, and `build/` is ignored
- WHEN an agent passes `git worktree remove ../foo@fix`
- THEN the exit code is 2, and stderr names `build/.env` and not `build/a.o`

#### Scenario: A clean that does not reach it

- GIVEN a project ignores `.env`, and has that file and a new file `a.txt`
- WHEN an agent passes `git clean -fd`, and then `git clean -fdx`
- THEN the first exits with 0 and saves `a.txt`, and the second exits with 2 and names `.env`

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::unsaved_secret_stops_the_command)'`

### `safeguard:failed-save-refuses-the-command` — A failed save refuses the command

If the save before a command of the list fails, then the hook MUST refuse the command and name the cause.

A save fails too when it needs more than 90 seconds, or when the configuration holds an error, because the hook then cannot tell the hidden files. A command that needs no save still runs.

#### Scenario: A folder that takes no save

- GIVEN the folder of the saves is read-only
- WHEN an agent passes `git reset --hard`, and then `git status`
- THEN the exit code of the first is 2 with the cause, and that of the second is 0

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::failed_save_refuses_the_command)'`

### `safeguard:broken-hook-lets-git-go-on` — A broken hook stops no command

If the hook cannot read its input or ends with an internal error, then it MUST exit with a code other than 2, and each agent then runs the command. The same holds where the program is missing. The user documentation states that no save exists then.

#### Scenario: An unknown input

- GIVEN an agent sends text that is no JSON object
- WHEN the hook reads it
- THEN the exit code is 64, and stderr names the problem

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::broken_hook_lets_git_go_on)'`

### `safeguard:lost-for-good-is-refused` — A command that no save covers is refused

When the text holds a git command that destroys the record of the repository or of the server, the hook MUST refuse it and name the reason and a safe way.

These are the commands with the answer `refuse` in the contract, and `rm` with a path that ends in `.git`. The contract also refuses `--no-verify`, because the hooks of a project are its checks, and an agent does not skip them. The hook reads each option by its place, so the text of a commit message decides nothing.

#### Scenario: The record of the repository

- GIVEN a repository with an amended commit
- WHEN an agent passes `git gc --prune=now`, `git filter-branch HEAD`, and `rm -rf .git`
- THEN each exit code is 2, and each reason names the command

#### Scenario: A skipped check and a message about it

- GIVEN a repository with a staged change
- WHEN an agent passes `git commit -n -m fix`, `git commit -anm fix`, `git commit -m "-n"`, and `git commit -m "explain --no-verify"`
- THEN the exit codes are 2, 2, 0, and 0

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::lost_for_good_is_refused)'`

### `safeguard:rebase-workflow-passes` — The whole rebase workflow passes

The hook MUST refuse no command of the rebase workflow in the contract, and save before each one that moves or discards work.

A command that goes on with an open rebase, such as `git rebase --continue`, runs with no save.

#### Scenario: From the branch to its removal

- GIVEN a clone with a local bare repository as its remote, and the hook before each command
- WHEN an agent makes a branch, commits, and pushes it, commits with `--fixup`, rebases with `--autosquash` onto a trunk that conflicts, aborts, rebases again, solves the conflict, continues, and pushes with `--force-with-lease --force-if-includes`, and then deletes the branch with `-D` after a squash merge
- THEN no command is refused, the remote holds the rebased branch, and the tip of the branch before each rebase is in a save

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::rebase_workflow_passes)'`

### `safeguard:force-push-has-one-safe-form` — A force push has one safe form

Where a push changes the commits of a remote branch, the hook MUST let it run only with `--force-with-lease`, and only to a branch that is not the trunk and not a release line.

It refuses `--force`, `-f`, and a refspec with `+`, also beside `--force-with-lease`, because they turn its check off. The trunk is the default branch that the clone knows for the remote, or `main` and `master` where it knows none. A release line is a branch below `release/` or `releases/`. A push that names no branch counts for the current one.

The hook cannot know that another person uses a branch. The text for the agents and the user documentation say so.

#### Scenario: Four pushes

- GIVEN a clone whose remote has the default branch `trunk`
- WHEN an agent passes a push of `fix` with `--force-with-lease`, one with `--force-with-lease -f`, one of `+fix`, and one of `trunk` with `--force-with-lease`
- THEN the exit codes are 0, 2, 2, and 2

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::force_push_has_one_safe_form)'`

### `safeguard:agent-file-holds-the-hook-entry` — The agent file holds the entry of the hook

When the user runs `agents-bunker safeguard entry <agent>`, the program MUST print the file, the exact entry, and each step that the agent needs after it, and change nothing.

The shipped files of Claude Code, Codex, and pi hold the entry. The one of OpenCode holds none on purpose, and the command then exits with 64 and says so. `agents-bunker doctor agents` notes for each agent if its file holds the entry.

#### Scenario: Set up one agent

- GIVEN the user puts the printed entry of Claude Code into the named file
- WHEN the user runs `agents-bunker doctor agents`, and then `agents-bunker safeguard entry opencode`
- THEN the first notes the entry for Claude Code only, and the second exits with 64

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::agent_file_holds_the_hook_entry)'`
