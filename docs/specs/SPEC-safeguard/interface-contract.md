# Safeguard interface contract

The public interface of `SPEC-safeguard.md` and `SPEC-saves.md`.

## Commands and flags

| Command                                           | Flag or argument    | Value                                   | Default               | Rule                                        |
| ------------------------------------------------- | ------------------- | --------------------------------------- | --------------------- | ------------------------------------------- |
| `agents-bunker safeguard hook`                    | none                | the input below on stdin                | none                  | `safeguard:hook-gives-one-of-three-answers` |
| `agents-bunker safeguard commands`                | none                | none                                    | none                  | `safeguard:hook-gives-one-of-three-answers` |
| `agents-bunker safeguard entry`                   | `<agent>`           | an agent file                           | required              | `safeguard:agent-file-holds-the-hook-entry` |
| `agents-bunker safeguard list`                    | `--all`             | none                                    | off                   | `saves:saves-can-be-found-and-restored`     |
| `agents-bunker safeguard show`                    | `<id>`              | a save                                  | required              | `saves:saves-can-be-found-and-restored`     |
| `agents-bunker safeguard restore`                 | `<id> [path...]`    | a save, and paths in it                 | each file of the save | `saves:saves-can-be-found-and-restored`     |
| `agents-bunker safeguard restore`                 | `--stash`           | the number of a stash entry in the save | none                  | `saves:saves-can-be-found-and-restored`     |
| `agents-bunker safeguard restore`                 | `--branch`, `--tag` | a branch or a tag in the save           | none                  | `saves:saves-can-be-found-and-restored`     |
| `agents-bunker safeguard list`, `show`, `restore` | `--of`              | the earlier path of a repository        | the current one       | `saves:saves-can-be-found-and-restored`     |

## Git commands

The strictest answer in a text wins: `refuse`, then `save`, then `run`. A row names the forms that decide. The short and the long form of an option count as the same. An option that no row names changes nothing where another row matches. A git command that matches no row above the last one has the answer of the last one.

| Command                                                                                                                                                                                                                                                                                                  | Form                                                                                                         | Answer   |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------ | -------- |
| `status`, `log`, `diff`, `show`, `blame`, `grep`, `ls-files`, `ls-remote`, `ls-tree`, `cat-file`, `rev-parse`, `rev-list`, `merge-base`, `describe`, `shortlog`, `for-each-ref`, `show-ref`, `config`, `remote`, `help`, `version`, `check-ignore`, `diff-tree`, `range-diff`, `format-patch`, `archive` | each                                                                                                         | `run`    |
| `init`, `clone`, `fetch`, `add`, `commit`, `notes`, `bisect`                                                                                                                                                                                                                                             | each                                                                                                         | `run`    |
| `mv`, `tag`, `switch`, `branch`                                                                                                                                                                                                                                                                          | each                                                                                                         | `run`    |
| `mv`, `tag`, `switch`, `branch`                                                                                                                                                                                                                                                                          | `-f`, `--force`, `-d` of `tag`, `-D`, `-M`, `-C`, `--discard-changes`                                        | `save`   |
| `merge`, `cherry-pick`, `revert`, `am`                                                                                                                                                                                                                                                                   | each                                                                                                         | `run`    |
| `merge`, `cherry-pick`, `revert`, `am`                                                                                                                                                                                                                                                                   | `--abort`, `--skip`, `--quit`                                                                                | `save`   |
| `checkout`                                                                                                                                                                                                                                                                                               | `-b` with no `-f`                                                                                            | `run`    |
| `reset`                                                                                                                                                                                                                                                                                                  | `--soft`                                                                                                     | `run`    |
| `restore`                                                                                                                                                                                                                                                                                                | `--staged` with no `--worktree`                                                                              | `run`    |
| `clean`                                                                                                                                                                                                                                                                                                  | `-n`, `--dry-run`                                                                                            | `run`    |
| `rebase`                                                                                                                                                                                                                                                                                                 | `--continue`, `--edit-todo`, `--show-current-patch`                                                          | `run`    |
| `pull`                                                                                                                                                                                                                                                                                                   | `--ff-only`                                                                                                  | `run`    |
| `stash`                                                                                                                                                                                                                                                                                                  | no subcommand, `push`, `list`, `show`, `apply`                                                               | `run`    |
| `worktree`                                                                                                                                                                                                                                                                                               | `list`, `add`                                                                                                | `run`    |
| `submodule`                                                                                                                                                                                                                                                                                              | no subcommand, `status`, `init`, `update` with no `--force`                                                  | `run`    |
| `reflog`                                                                                                                                                                                                                                                                                                 | no subcommand, `show`                                                                                        | `run`    |
| `reflog`                                                                                                                                                                                                                                                                                                 | `expire`, `delete`, `drop`                                                                                   | `refuse` |
| `gc`                                                                                                                                                                                                                                                                                                     | each                                                                                                         | `run`    |
| `gc`                                                                                                                                                                                                                                                                                                     | `--prune` with each value                                                                                    | `refuse` |
| `prune`, `filter-branch`, `filter-repo`                                                                                                                                                                                                                                                                  | each                                                                                                         | `refuse` |
| `update-ref`                                                                                                                                                                                                                                                                                             | `-d`                                                                                                         | `refuse` |
| `push`                                                                                                                                                                                                                                                                                                   | each                                                                                                         | `run`    |
| `push`                                                                                                                                                                                                                                                                                                   | `--force`, `-f`, a refspec with `+`, `--delete`, `-d`, a refspec with an empty source, `--mirror`, `--prune` | `refuse` |
| `push`                                                                                                                                                                                                                                                                                                   | `--force-with-lease` with no branch, or to the trunk or a release line                                       | `refuse` |
| `commit`, `am`                                                                                                                                                                                                                                                                                           | `--no-verify`, `-n`                                                                                          | `refuse` |
| `merge`, `pull`, `rebase`, `push`                                                                                                                                                                                                                                                                        | `--no-verify`                                                                                                | `refuse` |
| each other command, subcommand, or form, an alias included                                                                                                                                                                                                                                               | each                                                                                                         | `save`   |

### How the hook reads a text

- It reads each command between `;`, `&`, `&&`, `|`, `||`, line ends, and parentheses, and after a word of the shell such as `then` or `do`.
- It skips variable assignments, `env`, `command`, `time`, `timeout`, `nohup`, and `sudo` before `git`.
- It follows `cd <path>` and the options `-C`, `--git-dir`, and `--work-tree` of git to find the repository. Where it cannot, it takes the folder of the input.
- A quoted text and the body of a here-document are data and no command. The value of an option is no option. In a group of short options, such as `-anm`, each letter up to one that takes a value counts.
- Where the folder is in no repository, there is nothing to save, and a command with the answer `save` runs.

### Limits

These limits serve `safeguard:hook-gives-one-of-three-answers`.

- The hook reads the text only. It does not see a git command that another program, a script, `sh -c`, or git itself starts, and not what the configuration of git changes, such as the branch of a push.
- A save holds the state before the whole text, and no staged version that differs from the file.
- Work inside a submodule or a nested repository is in no save of the outer repository. The same holds for the content of an unchanged file that git-annex or Git LFS keeps elsewhere. A changed large file is in the save, whole.

### The rebase workflow

These commands serve `safeguard:rebase-workflow-passes`: `fetch`, `switch -c`, `worktree add`, `add`, `commit`, `commit --amend`, `commit --fixup`, `push -u`, `rebase` with `-i`, `--autosquash`, `--autostash`, `--onto`, and `--update-refs`, `pull --rebase`, `rebase` with `--continue`, `--abort`, `--skip`, and `--quit`, `push --force-with-lease --force-if-includes origin <branch>`, `reflog`, `reset --hard`, `switch`, `pull --ff-only`, `merge --ff-only`, `branch -d`, `branch -D`, and `worktree remove`.

## File formats

### The input of the hook

- Encoding and syntax: one JSON object in UTF-8 on stdin. An unknown field is ignored
- Rule: `safeguard:hook-gives-one-of-three-answers`

| Field                | Type   | Required | Meaning                              |
| -------------------- | ------ | -------- | ------------------------------------ |
| `tool_input.command` | string | yes      | The text of the shell command        |
| `cwd`                | string | yes      | The folder in which the command runs |

### `$XDG_STATE_HOME/agents-bunker/saves/<name>-<id>/` and `saves-unjailed/<name>-<id>/`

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

| Field        | Type            | Always present | Meaning               |
| ------------ | --------------- | -------------- | --------------------- |
| `files[]`    | list of strings | yes            | The path of each file |
| `stashes[]`  | table           | yes            | `{ number, message }` |
| `branches[]` | table           | yes            | `{ name, commit }`    |
| `tags[]`     | table           | yes            | `{ name, commit }`    |

### `agents-bunker safeguard commands --json`

- Stream: stdout
- Format: one JSON object with `commands[]`, each with `command`, `form`, `answer`, and `reason`
- Rule: `safeguard:hook-gives-one-of-three-answers`

### `agents-bunker safeguard entry --json`

- Stream: stdout
- Format: one JSON object with `file`, `entry`, the list `steps`, and `session_file` where the agent file has one. For Claude Code and Codex, `entry` is one JSON object that holds only `hooks`. It is valid as a whole file, and the user merges it into an existing one. For pi, it is the whole file of the extension
- Rule: `safeguard:agent-file-holds-the-hook-entry`

### A refusal of the hook

- Stream: stderr
- Format: one line with the git command, the reason, and the next step.
- Rule: `safeguard:lost-for-good-is-refused`

## Exit codes of the hook

| Code            | Meaning                                  | Rule                                        |
| --------------- | ---------------------------------------- | ------------------------------------------- |
| `0`             | The command can run                      | `safeguard:hook-gives-one-of-three-answers` |
| `2`             | The hook refuses the command             | `safeguard:hook-gives-one-of-three-answers` |
| each other code | The hook is broken, and the command runs | `safeguard:broken-hook-lets-git-go-on`      |

The other commands use [the exit codes of the program](../SPEC-program/interface-contract.md#exit-codes). A restore that would replace a branch or a tag, or leave the worktree, exits with 77.

## Facts about the hooks of the agents

These facts serve `safeguard:agent-file-holds-the-hook-entry` and `safeguard:broken-hook-lets-git-go-on`. They come from measurements of 2026-12-29 with Claude Code 2.1.358, Codex 0.167.0, and pi 1.11.0. The measurement of Codex used `~/.codex/hooks.json`. The same file in another folder that `CODEX_HOME` names comes from the documentation of Codex.

- In each agent, exit code 2 with a reason on stderr stops the command, and the model reads the reason. In Codex, exit code 2 with an empty stderr does not stop it, so each refusal prints its reason.
- In each agent, another exit code, a missing program, and a hook that reaches its timeout let the command run. The model sees no stderr of such a hook. So the entry sets a timeout of 120 seconds, which is longer than the limit of a save.
- Claude Code: the entry stands in `settings.json` in `~/.claude`, or in the folder that `CLAUDE_CONFIG_DIR` names, and holds the events `PreToolUse` and `PreSkillShellCommand` with the matcher `Bash`. The second one, from 2.1.332, gets the commands that a skill injects, which the first one never sees. Both send `tool_input.command` and `cwd`. Several hooks can run at the same time.
- Codex: the entry stands in `$CODEX_HOME/hooks.json` and holds the event `PreToolUse` with the same matcher and input. Codex skips the hook until the user trusts it, and again after each change of the entry. `codex exec` skips it with no message. By the public documentation, the user gives the trust with `/hooks` in Codex. It does not say where Codex keeps the trust, so a test with a login covers it for the folder of the sessions.
- pi: the entry is a small extension in `~/.pi/agent/extensions/`, or in `extensions/` of the folder that `PI_CODING_AGENT_DIR` names, that starts `agents-bunker safeguard hook` with the same input. The event `tool_call` holds the command in `event.input.command`, and the folder is in `ctx.cwd`. `{ block: true, reason }` stops the command, and so does an error in the extension. pi sets no time limit. So the extension catches each error of its own and sets the limit of 120 seconds itself.

## Facts about git

This fact serves `saves:saves-live-outside-the-repository`. It comes from a measurement with git 2.56.1.

- A store that borrows objects through `objects/info/alternates` loses a file of a save after an amend and a later `git gc` in the repository. A store with its own copy keeps it.
