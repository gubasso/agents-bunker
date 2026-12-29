# Safeguard Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`safeguard:hook-gives-one-of-three-answers` — The hook gives one of three answers](#safeguardhook-gives-one-of-three-answers--the-hook-gives-one-of-three-answers)
  - [`safeguard:work-is-saved-before-the-command` — The work is saved before the command runs](#safeguardwork-is-saved-before-the-command--the-work-is-saved-before-the-command-runs)
  - [`safeguard:lists-name-only-what-a-save-leaves-out` — A save holds everything that no list names](#safeguardlists-name-only-what-a-save-leaves-out--a-save-holds-everything-that-no-list-names)
  - [`safeguard:hidden-file-is-in-no-save` — A file that the jail hides is in no save](#safeguardhidden-file-is-in-no-save--a-file-that-the-jail-hides-is-in-no-save)
  - [`safeguard:unsaved-secret-stops-the-command` — A command that deletes an unsaved secret is refused](#safeguardunsaved-secret-stops-the-command--a-command-that-deletes-an-unsaved-secret-is-refused)
  - [`safeguard:failed-save-refuses-the-command` — A failed save refuses the command](#safeguardfailed-save-refuses-the-command--a-failed-save-refuses-the-command)
  - [`safeguard:broken-hook-lets-git-go-on` — A broken hook stops no command](#safeguardbroken-hook-lets-git-go-on--a-broken-hook-stops-no-command)
  - [`safeguard:lost-for-good-is-refused` — A command that no save covers is refused](#safeguardlost-for-good-is-refused--a-command-that-no-save-covers-is-refused)
  - [`safeguard:rebase-workflow-passes` — The whole rebase workflow passes](#safeguardrebase-workflow-passes--the-whole-rebase-workflow-passes)
  - [`safeguard:force-push-has-one-safe-form` — A force push has one safe form](#safeguardforce-push-has-one-safe-form--a-force-push-has-one-safe-form)
  - [`safeguard:saves-live-outside-the-repository` — The saves live outside the repository](#safeguardsaves-live-outside-the-repository--the-saves-live-outside-the-repository)
  - [`safeguard:same-state-is-saved-once` — The same state is saved once](#safeguardsame-state-is-saved-once--the-same-state-is-saved-once)
  - [`safeguard:program-deletes-no-save` — The program deletes no save](#safeguardprogram-deletes-no-save--the-program-deletes-no-save)
  - [`safeguard:saves-can-be-found-and-restored` — A save can be found and restored](#safeguardsaves-can-be-found-and-restored--a-save-can-be-found-and-restored)
  - [`safeguard:saves-are-open-and-tokens-are-closed` — A session reaches the saves and no token](#safeguardsaves-are-open-and-tokens-are-closed--a-session-reaches-the-saves-and-no-token)
  - [`safeguard:saves-are-not-trusted` — The program trusts neither the saves nor the repository](#safeguardsaves-are-not-trusted--the-program-trusts-neither-the-saves-nor-the-repository)
  - [`safeguard:agent-file-holds-the-hook-entry` — The agent file holds the entry of the hook](#safeguardagent-file-holds-the-hook-entry--the-agent-file-holds-the-entry-of-the-hook)

<!--TOC-->

## Purpose

An optional helper that saves the work of a repository before an agent runs a git command that can lose it, and gives the work back. It works with and without the jail. It helps against a mistake and is no security boundary. The commands, the list of git commands, and the facts about each agent are in [the interface contract](./SPEC-safeguard/interface-contract.md).

## Requirements

### `safeguard:hook-gives-one-of-three-answers` — The hook gives one of three answers

When an agent passes the text of a shell command to `agents-bunker safeguard hook`, the program MUST let it run, save the work and let it run, or refuse it, by the [list of the contract](./SPEC-safeguard/interface-contract.md#git-commands).

The hook reads each git command in the text. The strictest answer wins, and a refusal saves nothing. The hook never runs the command itself. It needs no configuration, no jail, and no gateway.

Where the text names `git` and the hook cannot tell the git command, or the list does not name it, the hook saves the work and lets the command run. Examples are an alias, a variable, and `sh -c`. A failed save then stops nothing. A text without the word `git` runs with no save.

`agents-bunker safeguard commands` prints the list, which is the only one in the program.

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

A save holds the tracked files as they are, the staged version of each file that differs, the new files, each stash entry, and the tip of each branch and of `HEAD`. A new file is one that git does not follow yet. Where the index holds a conflict, the save holds the files and no staged version, and does not fail for it.

Work inside a submodule is not in the save of the outer repository, so the hook refuses the commands that throw it away. A command inside the submodule saves the submodule. The user documentation states this limit.

#### Scenario: Each way to lose work

- GIVEN a repository with a changed file, another staged version of it, a new file, a stash entry, and a branch that is not merged
- WHEN the hook saves before `git reset --hard`, `git clean -fd`, `git stash drop`, and `git branch -D <branch>`, and each command then runs
- THEN each of the five is back, with the same content, after `agents-bunker safeguard restore`

#### Scenario: Another worktree

- GIVEN a linked worktree with a changed file and a new file, and an agent in the main checkout
- WHEN it passes `git worktree remove --force ../foo@fix`
- THEN the save holds both files of `foo@fix`

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::work_is_saved_before_the_command)'`

### `safeguard:lists-name-only-what-a-save-leaves-out` — A save holds everything that no list names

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

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::lists_name_only_what_a_save_leaves_out)'`

### `safeguard:hidden-file-is-in-no-save` — A file that the jail hides is in no save

The program MUST keep each file that the configuration or a catalog file hides in the jail out of each save, tracked or not, and no list brings one back.

Each session can read each save, so this also holds for a save on the host. A commit in a save can hold an earlier version of such a file, because the session can read the commits of the repository anyway.

#### Scenario: A hidden tracked file

- GIVEN `jail.hidden` names `~/Projects/foo/keys.json`, which git tracks, and the file has a change
- WHEN an agent on the host passes `git status` and `git reset --hard`, and the same two again after the user committed the file
- THEN the exit codes are 0, 2, 0, and 0, stderr names `keys.json`, and no save lists the file

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::hidden_file_is_in_no_save)'`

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

### `safeguard:saves-live-outside-the-repository` — The saves live outside the repository

The program MUST keep the saves of a repository in a folder of its own below `$XDG_STATE_HOME/agents-bunker/saves/`, with its own copy of each object, and write nothing into the repository.

The real path of the git folder names the folder of the saves, so linked worktrees share it, and two projects with one name do not. A value that an agent can write, such as the address of a remote, names nothing.

#### Scenario: The repository is gone

- GIVEN a save of a repository, whose commit was amended after it
- WHEN `git gc --prune=now` runs in the repository, and then its git folder is deleted
- THEN `agents-bunker safeguard restore` gives each file of the save back into a new repository at the same path

#### Scenario: Two projects with one name

- GIVEN `~/Projects/a/foo` and `~/Projects/b/foo` have the same remote
- WHEN the hook makes a save in each
- THEN `agents-bunker safeguard list` in one shows only its own save

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::saves_live_outside_the_repository)'`

### `safeguard:same-state-is-saved-once` — The same state is saved once

Where the last save of a repository holds the same state, the program MUST make no new save. A content that two saves share is stored once.

#### Scenario: Two commands with no change between them

- GIVEN a save before `git rebase origin/main` that changed nothing
- WHEN the hook saves again before `git rebase --abort`
- THEN `agents-bunker safeguard list` shows one save

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::same_state_is_saved_once)'`

### `safeguard:program-deletes-no-save` — The program deletes no save

The program MUST delete no save, and set no limit of age or size. No later command of git or of the program removes the content of a save. `setup --remove` leaves the saves too. The user documentation says where they are, that they only grow, and how to delete those of one repository or all of them by hand.

#### Scenario: An old save

- GIVEN a save of last year, and 100 later ones
- WHEN the hook makes one more
- THEN the old save still gives each of its files back

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::program_deletes_no_save)'`

### `safeguard:saves-can-be-found-and-restored` — A save can be found and restored

The program MUST list the saves of the current repository, show the content of one, and restore a file, a staged version, a stash entry, or a branch from it.

Before a restore writes into a worktree, it makes a save. It writes only inside the current worktree and never into a git folder, and it replaces no branch that has another tip. With `--of <path>`, each of the three commands reads the saves of a repository that was at that path. So the saves of a moved repository stay in reach. `list --all` names each path that has saves.

#### Scenario: A lost file

- GIVEN a save before `git reset --hard`, and a later change of the same file
- WHEN an agent runs `agents-bunker safeguard restore <id> src/a.rs`
- THEN the file has the content of the save, and a new save holds the later change

#### Scenario: A moved repository

- GIVEN `~/Projects/foo` has a save, and the user moved it to `~/Projects/bar`
- WHEN the user runs `agents-bunker safeguard list --of ~/Projects/foo` in `bar`
- THEN the output holds the save

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::saves_can_be_found_and_restored)'`

### `safeguard:saves-are-open-and-tokens-are-closed` — A session reaches the saves and no token

The jail MUST show `saves/` writable in each session, and nothing else of `$XDG_STATE_HOME/agents-bunker/`.

The program creates the folder with mode 0700 before the start. So a session can save in each repository that it can write, also in a new one. A session can read and delete the saves of other projects. The user documentation states this risk.

#### Scenario: A folder that does not exist yet

- GIVEN a service has a stored token, and `saves/` does not exist
- WHEN a session starts, makes a save, creates the link `saves/x` to `../tokens`, and reads the folder above and the link
- THEN the save is on the host, and both reads show no token

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::saves_are_open_and_tokens_are_closed)'`

### `safeguard:saves-are-not-trusted` — The program trusts neither the saves nor the repository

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

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::saves_are_not_trusted)'`

### `safeguard:agent-file-holds-the-hook-entry` — The agent file holds the entry of the hook

When the user runs `agents-bunker safeguard entry <agent>`, the program MUST print the file, the exact entry, and each step that the agent needs after it, and change nothing.

The shipped files of Claude Code, Codex, and pi hold the entry. The one of OpenCode holds none on purpose, and the command then exits with 64 and says so. `agents-bunker doctor agents` notes for each agent if its file holds the entry.

#### Scenario: Set up one agent

- GIVEN the user puts the printed entry of Claude Code into the named file
- WHEN the user runs `agents-bunker doctor agents`, and then `agents-bunker safeguard entry opencode`
- THEN the first notes the entry for Claude Code only, and the second exits with 64

Verify: `cargo nextest run --test acceptance -E 'test(=safeguard::agent_file_holds_the_hook_entry)'`
