# Safeguard interface contract

The public interface of `SPEC-safeguard.md` and `SPEC-saves.md`.

## Commands and flags

| Command                                           | Flag or argument    | Value                                   | Default                           | Rule                                        |
| ------------------------------------------------- | ------------------- | --------------------------------------- | --------------------------------- | ------------------------------------------- |
| `agents-bunker safeguard hook`                    | none                | the input below on stdin                | none                              | `safeguard:hook-gives-one-of-three-answers` |
| `agents-bunker safeguard commands`                | none                | none                                    | none                              | `safeguard:hook-gives-one-of-three-answers` |
| `agents-bunker safeguard entry`                   | `<agent>`           | an agent file                           | required                          | `safeguard:agent-file-holds-the-hook-entry` |
| `agents-bunker safeguard list`                    | `--all`             | none                                    | off                               | `saves:saves-can-be-found-and-restored`     |
| `agents-bunker safeguard show`                    | `<id>`              | a save                                  | required                          | `saves:saves-can-be-found-and-restored`     |
| `agents-bunker safeguard restore`                 | `<id> [path...]`    | a save, and paths in it                 | each file of the current worktree | `saves:saves-can-be-found-and-restored`     |
| `agents-bunker safeguard restore`                 | `--staged`          | none: the staged version of each path   | off                               | `saves:saves-can-be-found-and-restored`     |
| `agents-bunker safeguard restore`                 | `--stash`           | the number of a stash entry in the save | none                              | `saves:saves-can-be-found-and-restored`     |
| `agents-bunker safeguard restore`                 | `--branch`, `--tag` | a branch or a tag in the save           | none                              | `saves:saves-can-be-found-and-restored`     |
| `agents-bunker safeguard list`, `show`, `restore` | `--of`              | the earlier path of a repository        | the current one                   | `saves:saves-can-be-found-and-restored`     |

## Git commands

The strictest answer in a text wins: `refuse`, then `save`, then `run`. A row names the forms that decide. Each other form of the same command has the answer of the row without a form.

| Command                                                                                                                                                                                                                            | Form                                                                                                         | Answer   |
| ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------ | -------- |
| `status`, `log`, `diff`, `show`, `blame`, `grep`, `ls-files`, `ls-remote`, `ls-tree`, `cat-file`, `rev-parse`, `rev-list`, `merge-base`, `describe`, `shortlog`, `for-each-ref`, `show-ref`, `config`, `remote`, `help`, `version` | each                                                                                                         | `run`    |
| `init`, `clone`, `fetch`, `add`, `commit`, `notes`, `mv`, `bisect`                                                                                                                                                                 | each                                                                                                         | `run`    |
| `rm`                                                                                                                                                                                                                               | each                                                                                                         | `save`   |
| `tag`                                                                                                                                                                                                                              | each                                                                                                         | `run`    |
| `tag`                                                                                                                                                                                                                              | `-d`, `--delete`, `-f`, `--force`                                                                            | `save`   |
| `restore`                                                                                                                                                                                                                          | each                                                                                                         | `save`   |
| `checkout`                                                                                                                                                                                                                         | each                                                                                                         | `save`   |
| `checkout`                                                                                                                                                                                                                         | `-b` with no `-f`                                                                                            | `run`    |
| `switch`                                                                                                                                                                                                                           | each                                                                                                         | `run`    |
| `switch`                                                                                                                                                                                                                           | `-f`, `--force`, `--discard-changes`, `-C`, `--force-create`                                                 | `save`   |
| `reset`                                                                                                                                                                                                                            | each                                                                                                         | `save`   |
| `reset`                                                                                                                                                                                                                            | `--soft`                                                                                                     | `run`    |
| `clean`                                                                                                                                                                                                                            | each                                                                                                         | `save`   |
| `clean`                                                                                                                                                                                                                            | `-n`, `--dry-run`                                                                                            | `run`    |
| `stash`                                                                                                                                                                                                                            | each                                                                                                         | `run`    |
| `stash`                                                                                                                                                                                                                            | `drop`, `clear`, `pop`                                                                                       | `save`   |
| `branch`                                                                                                                                                                                                                           | each                                                                                                         | `run`    |
| `branch`                                                                                                                                                                                                                           | `-D`, `-M`, `-C`, `-f`, `--force`                                                                            | `save`   |
| `worktree`                                                                                                                                                                                                                         | each                                                                                                         | `run`    |
| `worktree`                                                                                                                                                                                                                         | `remove`                                                                                                     | `save`   |
| `rebase`                                                                                                                                                                                                                           | each                                                                                                         | `save`   |
| `rebase`                                                                                                                                                                                                                           | `--continue`, `--edit-todo`, `--show-current-patch`                                                          | `run`    |
| `pull`                                                                                                                                                                                                                             | each                                                                                                         | `save`   |
| `pull`                                                                                                                                                                                                                             | `--ff-only`                                                                                                  | `run`    |
| `merge`, `cherry-pick`, `revert`, `am`                                                                                                                                                                                             | each                                                                                                         | `run`    |
| `merge`, `cherry-pick`, `revert`, `am`                                                                                                                                                                                             | `--abort`, `--skip`, `--quit`                                                                                | `save`   |
| `submodule`                                                                                                                                                                                                                        | each                                                                                                         | `run`    |
| `submodule`                                                                                                                                                                                                                        | `update` with `--force`, `deinit` with `--force`                                                             | `refuse` |
| `reflog`                                                                                                                                                                                                                           | each                                                                                                         | `run`    |
| `reflog`                                                                                                                                                                                                                           | `expire`, `delete`                                                                                           | `refuse` |
| `gc`                                                                                                                                                                                                                               | each                                                                                                         | `run`    |
| `gc`                                                                                                                                                                                                                               | `--prune` with each value                                                                                    | `refuse` |
| `prune`, `filter-branch`, `filter-repo`                                                                                                                                                                                            | each                                                                                                         | `refuse` |
| `update-ref`                                                                                                                                                                                                                       | each                                                                                                         | `save`   |
| `update-ref`                                                                                                                                                                                                                       | `-d`                                                                                                         | `refuse` |
| `push`                                                                                                                                                                                                                             | each                                                                                                         | `run`    |
| `push`                                                                                                                                                                                                                             | `--force`, `-f`, a refspec with `+`, `--delete`, `-d`, a refspec with an empty source, `--mirror`, `--prune` | `refuse` |
| `push`                                                                                                                                                                                                                             | `--force-with-lease` to the trunk or a release line                                                          | `refuse` |
| `commit`, `am`                                                                                                                                                                                                                     | `--no-verify`, `-n`                                                                                          | `refuse` |
| `merge`, `rebase`, `push`                                                                                                                                                                                                          | `--no-verify`                                                                                                | `refuse` |
| each other command, an alias included                                                                                                                                                                                              | each                                                                                                         | `save`   |

### How the hook reads a text

- It reads each command between `;`, `&`, `&&`, `|`, `||`, line ends, and parentheses.
- It skips variable assignments, `env`, `command`, `time`, `timeout`, `nohup`, and `sudo` before `git`.
- It follows `cd <path>` and the options `-C`, `--git-dir`, and `--work-tree` of git to find the repository. Where it cannot, it takes the folder of the input.
- A quoted text, such as a commit message, is one argument and no command. The value of an option is no option. In a group of short options, such as `-anm`, each letter up to one that takes a value counts.
- Where the folder is in no repository, there is nothing to save, and the command runs.

### The rebase workflow

These commands serve `safeguard:rebase-workflow-passes`: `fetch`, `switch -c`, `worktree add`, `add`, `commit`, `commit --amend`, `commit --fixup`, `push -u`, `rebase` with `-i`, `--autosquash`, `--autostash`, `--onto`, and `--update-refs`, `pull --rebase`, `rebase` with `--continue`, `--abort`, `--skip`, and `--quit`, `push --force-with-lease --force-if-includes`, `reflog`, `reset --hard`, `switch`, `pull --ff-only`, `merge --ff-only`, `branch -d`, `branch -D`, and `worktree remove`.

## File formats

### The input of the hook

- Encoding and syntax: one JSON object in UTF-8 on stdin. An unknown field is ignored
- Rule: `safeguard:hook-gives-one-of-three-answers`

| Field                | Type   | Required | Meaning                              |
| -------------------- | ------ | -------- | ------------------------------------ |
| `tool_input.command` | string | yes      | The text of the shell command        |
| `cwd`                | string | yes      | The folder in which the command runs |

### `save-ignore`

- Place: the configuration folder
- Encoding and syntax: UTF-8, in the syntax of `.gitignore`. A pattern is relative to the root of each worktree
- Rule: `saves:lists-name-only-what-a-save-leaves-out`

### `$XDG_STATE_HOME/agents-bunker/saves/<name>-<id>/` and `private-saves/<name>-<id>/`

- Encoding and syntax: private to the program, mode 0700
- Rule: `saves:saves-live-outside-the-repository`, and `saves:saves-are-open-and-tokens-are-closed` for the choice of the folder

`<name>` is the name of the folder of the main checkout, and `<id>` comes from the real path of the git folder.

## Machine output

### `agents-bunker safeguard list --json`

- Stream: stdout
- Format: one JSON object with `saves[]`, the newest first
- Rule: `saves:saves-can-be-found-and-restored`

| Field                | Type   | Always present | Meaning                                                                                                                   |
| -------------------- | ------ | -------------- | ------------------------------------------------------------------------------------------------------------------------- |
| `saves[].id`         | string | yes            | The name of the save, which starts with its time in UTC                                                                   |
| `saves[].repository` | string | yes            | The real path of the git folder                                                                                           |
| `saves[].worktree`   | string | yes            | The root of the worktree                                                                                                  |
| `saves[].command`    | string | yes            | The name and the form that decided, such as `reset --hard`. No other argument is in the save, because it can hold a token |

### `agents-bunker safeguard show --json`

- Stream: stdout
- Format: one JSON object with the fields of one save above
- Rule: `saves:saves-can-be-found-and-restored`

| Field        | Type  | Always present | Meaning                                                                     |
| ------------ | ----- | -------------- | --------------------------------------------------------------------------- |
| `files[]`    | table | yes            | `{ path, staged }`, each file, and if a staged version of it is in the save |
| `stashes[]`  | table | yes            | `{ number, message }`                                                       |
| `branches[]` | table | yes            | `{ name, commit }`                                                          |
| `tags[]`     | table | yes            | `{ name, commit }`                                                          |
| `left_out[]` | table | yes            | `{ path, reason }`, each file that is left out as a secret or as hidden     |

### `agents-bunker safeguard commands --json`

- Stream: stdout
- Format: one JSON object with `commands[]`, each with `command`, `form`, `answer`, and `reason`
- Rule: `safeguard:hook-gives-one-of-three-answers`

### `agents-bunker safeguard entry --json`

- Stream: stdout
- Format: one JSON object with `file`, `entry`, and the list `steps`
- Rule: `safeguard:agent-file-holds-the-hook-entry`

### A refusal of the hook

- Stream: stderr
- Format: one line with the git command, the reason, and the next step. Each file of `safeguard:unsaved-secret-stops-the-command` has a line of its own
- Rule: `safeguard:lost-for-good-is-refused`

## Exit codes of the hook

| Code            | Meaning                                  | Rule                                        |
| --------------- | ---------------------------------------- | ------------------------------------------- |
| `0`             | The command can run                      | `safeguard:hook-gives-one-of-three-answers` |
| `2`             | The hook refuses the command             | `safeguard:hook-gives-one-of-three-answers` |
| each other code | The hook is broken, and the command runs | `safeguard:broken-hook-lets-git-go-on`      |

The other commands use [the exit codes of the program](../SPEC-program/interface-contract.md#exit-codes). A restore that would replace a branch or leave the worktree exits with 77.

## Facts about the hooks of the agents

These facts serve `safeguard:agent-file-holds-the-hook-entry` and `safeguard:failed-save-refuses-the-command`. They come from the documentation of each agent of 2026-12-28, and nobody measured them.

- Claude Code runs a `PreToolUse` hook with the matcher `Bash` before each shell command. It sends the command under `tool_input.command` and the folder under `cwd`. Exit code 2 stops the command, and the agent reads stderr. Another code than 0 and 2 does not stop it. The entry stands in `settings.json`.
- Codex has the same event, matcher, input fields, and exit code 2. The entry stands in `$CODEX_HOME/hooks.json`. Codex skips a new or changed hook until the user trusts it.
- In both agents, a hook that reaches its `timeout` does not stop the command. So the entry sets a `timeout` of 120 seconds, which is longer than the limit of a save.
- pi has no entry for a command. It loads each file in `~/.pi/agent/extensions/`. An extension gets the event `tool_call` before a tool runs, and stops it with `{ block: true, reason }`. So the entry for pi is a small extension that starts `agents-bunker safeguard hook` with the same input.

## Facts about git

These facts serve `saves:saves-live-outside-the-repository` and `saves:saves-are-not-trusted`. They come from measurements with git 2.56.1.

- A store that borrows objects through `objects/info/alternates` loses a file of a save after an amend and a later `git gc` in the repository. A store with its own copy keeps it.
- `git status` runs the command that `core.fsmonitor` in the configuration of the repository names.
- `git worktree remove` deletes ignored files with no warning.
- `git status --ignored` prints an ignored folder as one line. With `--untracked-files=all`, it prints each file.
