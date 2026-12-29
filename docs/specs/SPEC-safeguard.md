# Safeguard Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`safeguard:hook-gives-one-of-three-answers` — The hook gives one of three answers](#safeguardhook-gives-one-of-three-answers--the-hook-gives-one-of-three-answers)
  - [`safeguard:work-is-saved-before-the-command` — The work is saved before the command runs](#safeguardwork-is-saved-before-the-command--the-work-is-saved-before-the-command-runs)
  - [`safeguard:failed-save-refuses-the-command` — A failed save refuses the command](#safeguardfailed-save-refuses-the-command--a-failed-save-refuses-the-command)
  - [`safeguard:broken-hook-lets-git-go-on` — A broken hook stops no command](#safeguardbroken-hook-lets-git-go-on--a-broken-hook-stops-no-command)
  - [`safeguard:lost-for-good-is-refused` — A command that no save covers is refused](#safeguardlost-for-good-is-refused--a-command-that-no-save-covers-is-refused)
  - [`safeguard:rebase-workflow-passes` — The whole rebase workflow passes](#safeguardrebase-workflow-passes--the-whole-rebase-workflow-passes)
  - [`safeguard:force-push-has-one-safe-form` — A force push has one safe form](#safeguardforce-push-has-one-safe-form--a-force-push-has-one-safe-form)
  - [`safeguard:agent-file-holds-the-hook-entry` — The agent file holds the entry of the hook](#safeguardagent-file-holds-the-hook-entry--the-agent-file-holds-the-entry-of-the-hook)

<!--TOC-->

## Purpose

An optional helper that saves the work of a repository before an agent runs a git command that can lose it, and gives the work back. It works with and without the jail. It helps against a mistake and is no security boundary. Where a save lives and how it comes back belong to `SPEC-saves.md`. The commands, the list of git commands, and the facts about each agent are in [the interface contract](./SPEC-safeguard/interface-contract.md).

## Requirements

### `safeguard:hook-gives-one-of-three-answers` — The hook gives one of three answers

When an agent passes the text of a shell command to `agents-bunker safeguard hook`, the program MUST let it run, save the work and let it run, or refuse it, by the [list of the contract](./SPEC-safeguard/interface-contract.md#git-commands).

The strictest answer of all git commands in the text wins, and a refusal saves nothing. The hook never runs the command itself, and it needs no configuration, no jail, and no gateway. A git command that the list does not name, an alias included, has the answer `save`. `agents-bunker safeguard commands` prints the list, which is the only one in the program.

The user documentation states the [limits of the contract](./SPEC-safeguard/interface-contract.md#limits).

#### Scenario: Three commands

- GIVEN a repository with a changed file, and a user with no configuration of the program
- WHEN an agent passes `git status`, then `cd src && git -C .. reset --hard`, and then `git reflog expire --expire=now --all`
- THEN the exit codes are 0, 0, and 2, and only the second made a save

#### Scenario: A command that the list does not name

- GIVEN `git nuke` is an alias of the user for `reset --hard`
- WHEN an agent passes `git nuke`
- THEN the exit code is 0, and a save holds the changed file

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::hook_gives_one_of_three_answers)'`

### `safeguard:work-is-saved-before-the-command` — The work is saved before the command runs

When the answer is to save, the hook MUST finish a save of each worktree that the command names before it exits with 0.

A save holds what git would track: each tracked file as it is, and each new file that git does not ignore. It also holds each stash entry, each branch, and each tag as they are. A changed or a new file is stored whole, and an unchanged one as git holds it. A symbolic link is stored as a link, as git tracks it. No filter runs, also not one that the user defined. Two hooks at the same time each end with a complete save. An ignored file, such as `.env`, is in no save and stops no command. The user documentation says that the user keeps a copy of ignored files in another way.

A file counts as unchanged where its size and its times equal those that git recorded for it. In each case of doubt, for example where a file is as new as that record, the save stores it whole, so no work is lost. The user documentation says that a changed large file takes its full size in each save. It also says that a copied project with many large files can pass the 90 seconds of `safeguard:failed-save-refuses-the-command` one time, and that `agents-bunker run -- git status` in that project writes the records again.

#### Scenario: Each way to lose work

- GIVEN a repository with a changed file, a new file, a stash entry, and a branch that is not merged
- WHEN the hook saves before `git reset --hard`, `git clean -fd`, `git stash drop`, and `git branch -D <branch>`, and each command then runs
- THEN each of the four is back, with the same content, after `agents-bunker safeguard restore`

#### Scenario: Another worktree

- GIVEN a linked worktree with a changed file and a new file, and an agent in the main checkout
- WHEN it passes `git worktree remove --force ../foo@fix`
- THEN the save holds both files of `foo@fix`

#### Scenario: An ignored file

- GIVEN a project ignores `.env` and has that file and a new file `a.txt`
- WHEN an agent passes `git clean -fdx`
- THEN the exit code is 0, and the save holds `a.txt` and not `.env`

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::work_is_saved_before_the_command)'`

### `safeguard:failed-save-refuses-the-command` — A failed save refuses the command

If the save before a git command fails or needs more than 90 seconds, then the hook MUST refuse the command and name the cause.

A command with the answer `run` still runs, so the daily work goes on.

#### Scenario: A folder that takes no save

- GIVEN the folder of the saves is read-only
- WHEN an agent passes `git reset --hard`, `git status`, `git fetch`, `git commit -m x`, and `git push origin fix`
- THEN the exit code of the first is 2 with the cause, and that of each other one is 0

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::failed_save_refuses_the_command)'`

### `safeguard:broken-hook-lets-git-go-on` — A broken hook stops no command

If the hook cannot read its input or ends with an internal error, then it MUST exit with a code other than 2, and each agent then runs the command.

The same holds where the program is missing or crashes. This is by design, because a broken helper does not stop each shell command of an agent. The user documentation says so, and that no save exists then.

#### Scenario: An unknown input

- GIVEN an agent sends text that is no JSON object
- WHEN the hook reads it
- THEN the exit code is 64, and stderr names the problem

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::broken_hook_lets_git_go_on)'`

### `safeguard:lost-for-good-is-refused` — A command that no save covers is refused

When the text holds a git command that destroys the record of the repository or of the server, the hook MUST refuse it and name the reason and a safe way.

These are the commands with the answer `refuse` in the contract, and `rm` with a path that ends in `.git` or `.git/`. The contract also refuses `--no-verify`, because the hooks of a project are its checks, and an agent does not skip them.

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

Where a push changes the commits of a remote branch, the hook MUST let it run only with `--force-with-lease` and the name of the branch, and only to a branch that is not the trunk and not a release line.

It refuses `--force`, `-f`, and a refspec with `+`, also beside `--force-with-lease`, because they turn its check off. The trunk is the default branch that the clone knows for the remote, or `main` and `master` where it knows none. A release line is a branch below `release/` or `releases/`.

The hook cannot know that another person uses a branch. The text for the agents and the user documentation say so.

#### Scenario: Five pushes

- GIVEN a clone whose remote has the default branch `trunk`
- WHEN an agent passes a push of `fix` with `--force-with-lease`, one with `--force-with-lease -f`, one of `+fix`, one of `trunk` with `--force-with-lease`, and one with `--force-with-lease` and no branch
- THEN the exit codes are 0, 2, 2, 2, and 2

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::force_push_has_one_safe_form)'`

### `safeguard:agent-file-holds-the-hook-entry` — The agent file holds the entry of the hook

When the user runs `agents-bunker safeguard entry <agent>`, the program MUST print the file, the exact entry, and each step that the agent needs after it, and change nothing.

The shipped files of Claude Code, Codex, and pi hold the entry. The one of OpenCode holds none on purpose, and the command then exits with 64 and says so. For Codex, a step and the user documentation say that no save exists until the user trusts the hook, and again after each change of the entry. The user gives this trust in each of the two folders, and for the sessions inside a session. The check `safeguard-entry` of `agents-bunker doctor agents` says for each of the three agents that `doctor:only-enabled-parts-are-checked` covers if its file holds the entry. Where the file of Codex holds it, the check also names the step to trust the hook.

A session of Codex or pi reads the entry only from the file in the folder of `agents:sessions-have-a-folder-of-their-own`. So the command also prints that file, and a step says to put the same entry there. On the host, the check covers both files, and in a session only the second one. As long as the file of the host holds the entry and the second one does not, each start of that agent with `agents-bunker run` prints one line on stderr that names this step. The start reads the two files only for this answer and prints nothing of them. In the folder of the sessions, the start and the check read only a regular file and follow no link. Anything else there, and each file that the program cannot read, counts as a missing entry and stops no start.

The user documentation says that the safeguard protects from an accident, and not from a session that wants to get around it. A session can change its own folder, so it can also remove the hook there.

#### Scenario: Set up one agent

- GIVEN the commands of Claude Code and Codex are on the host, and the user puts the printed entry of Claude Code into the named file
- WHEN the user runs `agents-bunker doctor agents`, and then `agents-bunker safeguard entry opencode`
- THEN the first prints one check `safeguard-entry`, which says that Claude Code has the entry and Codex has none, and the second exits with 64

#### Scenario: The sessions have no entry

- GIVEN the file of Codex on the host holds the entry, and the folder of its sessions has no `hooks.json`
- WHEN the user starts Codex with `agents-bunker run`, and then again after a session put a link to the file of the host in that place
- THEN Codex starts both times, and each start prints one line on stderr that names the file in the folder of the sessions

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::agent_file_holds_the_hook_entry)'`
