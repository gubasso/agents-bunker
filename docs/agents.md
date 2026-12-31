# Agents

An agent file tells the program what one coding agent needs in the jail: its paths, its arguments, its variables, and its login. The program ships four: `claude` for Claude Code, `codex`, `opencode`, and `pi`. Any other command also starts in the jail, with no agent file.

## Start an agent

```bash
cd ~/Projects/foo
agents-bunker setup --yes
agents-bunker run -- claude
```

`agents-bunker setup --yes` creates each missing path that a session writes, for the configuration, for each file in use, and for each agent whose command is on the `PATH`. It prints each path that it creates, and it replaces no file.

The base name of the command selects the agent file. If several agent files name the same command, the one with the name of the command counts. If none has that name, the start stops with exit code 78 and names the files.

`--profile` picks another agent file, for example for a command with another name:

```bash
agents-bunker run --profile claude -- my-wrapper
```

If an agent starts another agent in its session, name the second one in the configuration. The jail then opens the paths of both in each session:

```toml
agents = ["claude"]
```

Each session can read the visible login files of every named agent. Name only the agents that you need. A named agent that takes its login from a variable is not logged in where another agent starts it.

## Write an agent file

Put the file in `~/.config/agents-bunker/agents/<name>.toml`. `agents-bunker catalog view agents/claude` prints an example. A file with `extends` starts from another one:

```toml
version = 1
description = "Claude Code with one more folder"
extends = "claude"
command = "claude-work"
show = ["~/Documents/manuals/"]
```

- The lists of both files join, and the lines and the arguments of the extended file come first. In a folder that the extended file closes, a line of your file opens only a place inside that it names with no wildcard. What the extended file closes below that place stays closed. If the extended file names a place below it under `show`, a line of `write` opens nothing more. [The jail](./jail.md#open-and-close-paths) states the form of a line.
- The variables under `env` join by name. The file that extends wins.
- In `args`, `{$NAME}` stands for the real folder of the variable `NAME` of `session.folders`. Write the quotes around it that the agent needs. If the path holds a quote, a control character, or one of `\*?[]{}`, the start stops with exit code 78. An argument with this folder does not cover a login file in another folder.
- For each other field, the file that extends wins. A required field, such as `command`, can come from either file.
- If two entries of `session_files` lead to the same file, the entry of the file that extends counts, as a whole. Write the full content there.

To change a shipped file and keep the rest of it, give your file its name and let it extend that name. This `claude.toml` counts at each start of `claude`, with no `--profile`, and for each other file that extends `claude`:

```toml
version = 1
description = "Claude Code with my settings"
extends = "claude"
args = ["--verbose"]
```

A file with the name of a shipped file and no such `extends` replaces the shipped file as a whole. A file that names itself where no shipped file has the name, or files that extend each other in a circle, stop the start with exit code 78.

A variable of the configuration wins over the same variable of an agent file, and an agent file wins over your shell. If the file of the started agent and the file of a tool or of a service set one variable to different values, the start stops with exit code 78 and names both.

A mistake in an agent file stops each command that reads the configuration, also if no session uses the file. The message names the file and the line.

`session_files` puts a file of its own into the jail, in the place of the file of the host. In its text, `{main_checkout}` stands for the main folder of the repository. If a session can write in the folder of that file, the start stops with exit code 78.

## A folder for the sessions

Each of the four agents renews its login in a file. The sessions of each agent have a folder of their own, with a login of their own beside the one of the host. It is below `~/.local/share/agents-bunker/clients/`, and its files stay for the next session.

| Agent       | Folder          | What a session does not see of the host                                               |
| ----------- | --------------- | ------------------------------------------------------------------------------------- |
| Claude Code | `claude/login`  | The login                                                                             |
| Codex       | `codex/data`    | The login, the settings, the extensions, the MCP servers, and the older conversations |
| pi          | `pi/data`       | The login, the settings, the extensions, the MCP servers, and the older conversations |
| OpenCode    | `opencode/data` | The login and the older conversations                                                 |

The folder of Claude Code holds only logins. [Claude Code in a session](#limits-of-claude-code-in-a-session) states what a session sees of its other files.

A session of OpenCode reads the settings and the plugins of the host and cannot change them. A key in these files is visible to each command of the session. OpenCode was tried in the jail with a made-up login, and not with a real one.

Log in once in a session, as you do on the host. This is also necessary where Codex keeps its login in the key store of the desktop. The first start names the folder and the reason.

To use your settings of Codex or pi in the sessions, copy the files into the folder.

Never start an agent on the host with this folder. A session can put a command there, and the agent then runs it outside the jail.

If `~/.local/share` is a link into a repository, the logins of the sessions stand there too. A session in that repository can then commit its own login. Keep that folder outside the projects folders.

All sessions of an agent share the folder. A command that one session puts there can run in a later session of another project. It then runs in the jail, with the variables of that project.

### Your own folder

If your shell sets `CODEX_HOME` or `PI_CODING_AGENT_DIR`, the start stops with exit code 78. Unset the variable, or open your folder in an agent file of your own, such as `~/.config/agents-bunker/agents/codex.toml`:

```toml
version = 1
extends = "codex"
write = ["$CODEX_HOME/"]
```

The line belongs into the agent file, and not into `jail` of the configuration. A line there opens the folder for each session, and then each session that does not use this agent stops where the folder holds a login.

A session can then write in that folder. If the folder holds a login, each session that does not use this agent stops with exit code 78. If you also use the folder outside the jail, a session can put a command there that the agent starts on the host.

If you open a folder above your own folder, a session of another agent sees its other files, and for Codex also the socket of its server. The login stays hidden. Open no folder above it, or name the place under `hidden_folders` of an agent file of your own.

No line opens `~/.codex` or `~/.pi` for the variable, because each session hides them. Unset the variable, or set another folder. The third way is a copy of the agent file in `~/.config/agents-bunker/agents/`, with a smaller list:

- For Codex, name only `~/.codex/app-server-control` under `hidden_folders`.
- For pi, take the field out.

After that, if your shell does not set the variable, a session of another agent sees the login in this folder where a line opens the folder, or where the folder stands in a project.

The option `--agent-dir` of pi picks another folder. The jail still shows only the opened folders.

### Your own agent file

`session.folders` names a variable or a path, and one plain name for the folder:

```toml
[session.folders]
MY_AGENT_HOME = "data"
"$XDG_DATA_HOME/my-agent" = "state"
```

The value is a plain name and never a folder of the host. To use a folder of the host, set the variable in your shell, and [open that folder](#your-own-folder) with a line of `write` in an own agent file. An agent on the host that uses the same folder shares its login with the session.

If two agent files in use name the same variable, the session uses the folder of the agent that it starts, and else the one of the first agent under `agents`. No message comes, so choose with the order of `agents`. The other file then shows no login in its own folder.

Do not set such a variable under `jail.env` or `projects."<folder>".env`. With another `CODEX_HOME` there, each command can read a login of Codex in that folder.

The program sets the variable to the folder. If `env` of the configuration sets the same variable, that value wins, and a value of your shell stops nothing. In each path of the agent file, the variable stands for that folder. In an agent file that does not name the variable here, it has the value of your shell. With a path, the jail shows the folder at that path and sets no variable. A path of `jail.protected` and a `!` line win over it. To hide a file in this folder, name its path in the jail, such as `!~/.tool/private`. A line with the place of the folder on the host does not hide it.

The path can be a link that no session can change, for example a link to another disk. The session then finds its folder there, and the place behind the link stays as it is on the host. If the path leads into a folder of `jail.projects`, or through a link there, the start stops with exit code 78. Name a real folder outside the projects folders.

## Hidden folders of the host

`hidden_folders` names the folders that lead to a server of an agent on the host or hold its login. Each session hides them, whichever agent runs, also if you open a folder above them. So a session of another agent does not see the settings and the logins of OpenCode, Codex, and pi on the host.

- In a session of the agent itself, the folder is empty, except for what the agent file or your configuration opens inside it. A line of the configuration opens a path there only with no wildcard, and no line opens the whole folder.
- If you name the folder of a server inside a hidden folder, or a file in it, a session of that agent reaches the server on the host. That server runs its tools outside the jail.
- If you open a folder above a missing one, the program creates it empty on the host. For example, the home folder gets a new `~/.codex`.
- A copy of a shipped agent file replaces it. If the copy has no `hidden_folders`, it hides nothing.
- A hidden folder does not close the port of a server. Only its password protects the server.

If a link that a session can change leads to such a folder, the start stops with exit code 78. Make a real folder at that place, and link the single files in it.

## Logins

### A hidden login

Each session hides each file of `login.files`, of each agent file, in use or not. The exception is [a visible login](#a-visible-login). If a session reads the folder of a login file, the jail shows a private folder with the other entries.

If a session can write the folder of the login file, or the repository around it, the start stops with exit code 78. A login file that does not exist stops no start. Use one of these ways out:

- Move the login file out of the repository or the folder. For example, make `~/.claude` a real folder, and link only the other files in it. To move only the file behind a link is not enough, because Claude Code writes its login at the same place again.
- If the agent file has `login.token_env`, use [a login token](#a-token-from-your-shell) and delete the login file.

If a link leads to the login file, [the rules for a link to a secret](./jail.md#a-link-to-a-secret) hold. The real place then belongs in an own agent file.

If you need such a login in a session, write an own agent file with a reason in `login.visible_reason`. Start the agent with it, or list it under `agents`. The session can then read this login, but it cannot renew it. A reason opens no login in a folder under `hidden_folders`, such as `~/.codex`. A file that extends `claude` cannot show the login of the host either, because its reason covers only the login of the sessions. A line of `jail.show` for the login stops the start. If one of two agent files in use or listed under `agents` hides a login that the other one shows, the start stops too. Take one of the two agents out of `agents`, and not the one that the session starts.

Two risks stay:

- A session that can write the folder of a login file can read a login that comes there while it runs. If the settings of an agent stand in a repository, end the sessions there before a login on the host, or use a login token and delete the login file.
- The program reads a variable such as `CODEX_HOME` from the shell that starts the session. It does not know a folder that only another shell names, so it does not hide the login there.

### A token from your shell

Claude Code takes its login token from the variable `CLAUDE_CODE_OAUTH_TOKEN`. On the host, `claude setup-token` prints such a token. If you start the agent itself, the program gives the token to the command through a pipe. The variable is then absent from each process in the jail.

A login token of Claude Code ends after one year. The warning of Claude Code before the end covers only a normal login. A session with a token has no Remote Control and no connectors of claude.ai.

An own agent file gets the token only where it names `login.token_env` and `login.pipe_env`, itself or through `extends`.

Each other session gets no token from your shell. The program removes the login variable of each agent file, also where `agents` does not name the file. So a script or a shell in a plain session that calls `claude` gets no token, and a Claude Code that another agent starts is not logged in. On the host, start the agent itself with `agents-bunker run -- claude`, or start the script with the agent file:

```bash
agents-bunker run --profile claude -- ./my-script
```

Inside a running session, `agents-bunker run` gives no token either.

A token of an agent that the session starts or that `agents` names also hides the login file of that agent. In place of the folder with that file, the session has an empty folder that it cannot write:

- A login that you make in such a session does not stay.
- An own agent file that gives the whole state folder of its agent under `session.folders` sees none of the other files there either.
- Claude Code does not find the secret options that a plugin keeps in the shared folder.
- If `agents` names two accounts and the first one has a token, a session that starts neither of them has no login.

If a session gets a token, take the line for the login file out of your own agent file.

A named agent with a token has no token and no login file where another agent starts it. To give it a login there, name an own agent file in its place that extends it and sets nothing else. Then log in once with `--profile <that file>`. Each command of the other sessions can then read that login. This does not work where the token comes from a variable of your shell.

If your wrapper needs the browser login beside a named agent with a token, give the wrapper a login folder of its own under `session.folders`.

Do not set a token under `jail.env` or `projects."<folder>".env`. It stays in the environment of each other session, and each process there can read it. [The key `logins.<agent>`](#a-token-from-a-file-or-a-command) is the better place.

The agent itself holds the token. A command that the agent starts can possibly read it from the pipe, if the agent leaves the pipe open.

### A token from a file or a command

To keep the token out of your shell, name its source under `logins` in `~/.config/agents-bunker/config.toml`. The name of the key is the name of the agent file. The source is a file or a command:

```toml
[logins]
claude = { file = "~/secrets/claude-token" }
```

```toml
[logins]
claude = { command = "pass show claude-token" }
```

At each start of that agent, the program reads the source on the host. The first line is the token, and the agent gets it through the pipe. A token under `env` wins over the one of your shell, and the one of your shell wins over `logins`. If one of the first two counts, the program does not read the source. The key counts for no other agent file, also not for one that extends `claude`. The agent file must name `login.token_env`.

In each session, also where the program does not read the source, the key counts as a token. [The login file of the agent](#a-token-from-your-shell) is then hidden. If the token of one agent hides the login of the agent that you start, a message names both agents and the two ways out.

For a `file`:

- Only you can own, read, and write the file. If another user owns it, or its mode lets others read or write it, the start stops with exit code 78. `chmod go= <file>` corrects the mode. If the file is a link, the owner and the mode of its target count.
- If the file is missing, or a variable in its path is not set or empty, the start stops with exit code 70.
- Each session hides the file by [the rules for a secret file](./jail.md#a-secret-file).

For a `command`:

- The command runs with `sh` in the folder `/`. A relative path in it does not work, so write each full path.
- The command gets the variables of your shell, because a password manager needs some of them.
- The command must print its secret only to the standard output. If it fails, the program shows its error output, and says that it withholds the standard output.
- The program accepts at most 64 KiB of output. For a `file` and a `command`, the first line has at most 8 KiB. If a source is empty, too long, or fails, the start stops with exit code 70.
- If stdin and stderr are a terminal, the command can ask you there, with no time limit. Ctrl+C ends the command and the start.
- If one of the two is no terminal, the command cannot ask, and it has 30 seconds. An example is `cat notes | agents-bunker run -- claude -p`. Unlock your password manager first. The limit holds also after the end of the start.
- A process that leaves the process group of the command escapes this limit.
- If stdin and stderr are a terminal, a stop signal to the start alone leaves the command alive.

### A visible login

An agent that renews its login needs the file itself. Its agent file then states the reason in `login.visible_reason`, and the jail shows the file itself. The reason counts only where the agent file is in use or listed under `agents`. The file is never a copy, because a copy is out of date after the renewal. For an agent with a folder for the sessions, it is the file in that folder. Each command of a session can read that login and send it away. To see each such file with its reason, run this command:

```bash
agents-bunker doctor agents
```

In a session of another agent, the command that starts a named Codex can read the login of Codex.

If one of the files under `login.files` is in a folder of `session.folders`, the reason covers only the files there. The jail then hides each other one.

A visible login of the host, outside such a folder, is read-only. A line of `write` that names the file or a folder above it opens it for writing, in the agent file or in the configuration. So if you open a folder for writing, a session can change each visible login in it.

- An agent with a read-only login cannot save a renewed one, and the login of the host can then get lost. A login in [a folder for the sessions](#a-folder-for-the-sessions) is the better way.
- The program creates no missing login file of the host. If the file does not exist yet, log in once on the host first. A login that the agent makes in a session is otherwise gone at its end, except where a line of `write` opens the folder of the file.
- A command of the session can put another account into a file that it can write. Later conversations then go to that account.

## The project files of an agent

The jail keeps the project files that can start a command read-only, such as `.claude/settings.json` and `.codex/config.toml`. [Projects](./projects.md#protect-more-files-of-a-project) states how, and with which limits. Beside the build scripts of a project, two risks stay for each agent:

- A session can change the skills, the commands, and the subagents of a project. One of them can start a command when you later use it outside the jail. Git shows you such a change before a commit only where it tracks the folder.
- Codex and OpenCode also read such files in each folder from the root of the project down to the current folder. The list covers only the root.

To protect more files, name them under `jail.protected_project_files`.

For Claude Code, one more risk stays. A session can write a folder with the plugin file `.claude-plugin/plugin.json` into `.claude/skills` of the project. Claude Code outside the jail then starts the hooks of that folder at its next start in the project, if you trusted the project. Nobody has to use the skill. The [documentation of Claude Code](https://code.claude.com/docs/en/plugins/loading) says this, and nobody tried it. There are two ways out:

- Start Claude Code through `agents-bunker`.
- Add `.claude/skills` to `jail.protected_project_files`. This protects the folder only in a main checkout, and only where it exists at the start.

## The login of Claude Code

With no token, Claude Code asks for a login in the first session. Each later session of every project uses this login. The login of the host stays hidden, and the settings are still those of the host. The first start names the folder and the reason.

- If a session ends with SIGKILL or a loss of power while Claude Code renews the login, all sessions can lose it. The next start can then fail for about one minute, and after that Claude Code asks for a login. After one new login, each open session goes on.
- Each command in a session can read and change this login. `/status` shows the account. The two ways out are [a login token](#a-token-from-your-shell) and [the sandbox](#the-sandbox-of-claude-code).
- A hook, a local MCP server, and each other program that the settings or a plugin name can possibly read and change the login, also with the sandbox.
- If `agents` names `claude`, each command in a session of another agent can read the login, except where Claude Code gets a token.
- The maker does not document the variable `CLAUDE_SECURESTORAGE_CONFIG_DIR`, which names the folder. If a new version ignores it, Claude Code asks for a login in each session.
- The folder can possibly also hold the logins of MCP servers and the secret options of plugins that a session made. They then stay for each later session of every project.
- Sessions with another `CLAUDE_CONFIG_DIR` use the same login. So does an agent file that extends `claude`.

For a second account, write an own agent file with a login folder of its own, such as `~/.config/agents-bunker/agents/claude-work.toml`:

```toml
version = 1
description = "Claude Code with the account of my work"
extends = "claude"

[session.folders]
CLAUDE_SECURESTORAGE_CONFIG_DIR = "login"
```

Start it with `agents-bunker run --profile claude-work -- claude`, and log in once. For a program that keeps other logins, name the folder of such a login in the same way. All sessions with that folder share its login, and no other session sees it.

### The sandbox of Claude Code

With these settings of Claude Code, its commands cannot read the login. The maker says that the sandbox is no security boundary. Write them into `~/.config/agents-bunker/agents/claude.toml`, so they count at each start of `claude`:

```toml
version = 1
description = "Claude Code with its sandbox"
extends = "claude"
args = [
  "--settings",
  '{"sandbox":{"enabled":true,"failIfUnavailable":true,"allowUnsandboxedCommands":false,"filesystem":{"allowWrite":["~/"]},"network":{"allowedDomains":["*"],"allowAllUnixSockets":true}},"permissions":{"deny":["Read(/{$CLAUDE_SECURESTORAGE_CONFIG_DIR})","Edit(/{$CLAUDE_SECURESTORAGE_CONFIG_DIR})"]}}',
]
```

- Keep the `/` before `{$CLAUDE_SECURESTORAGE_CONFIG_DIR}`. The path needs two slashes at its start. With one slash, the two rules do nothing and give no warning.
- A second `--settings`, in the start or in another agent file, removes this protection with no message. Put your own settings into `~/.claude/settings.json`.
- If a tool or a wrapper passes its own `--settings`, put these settings there. Write the real path of the login folder with two slashes, because the program fills in the variable only in an agent file.
- A command under `sandbox.excludedCommands`, each program that it starts, and a command that you type after `!` run outside the sandbox. They can read and change the login.
- A cache outside the home folder needs its own line under `allowWrite`.
- A command cannot reach a server that an earlier command started. Start and use the server in one command.
- The maker does not document the value `*`, so an update of Claude Code can break it.

## The login of Codex

A command of Codex cannot read the folder of the sessions, and its network is open. This has limits:

- Do not start Codex with `--sandbox`, with `--dangerously-bypass-approvals-and-sandbox`, or with your own `default_permissions` or `permissions`. Its commands can then read the login of the sessions. The same holds for such a value in `args` of your own agent file.
- In the menu `/permissions`, stay on the entry `agents-bunker`. Each other entry, also "Read Only", opens the login of the sessions to the commands of Codex from the next `/new` on. If you go back to `agents-bunker` or start Codex again, the login is closed again. No message warns you when you pick another entry. If you want a question before each command and a closed login, tell Codex [not to trust the project](#a-server-that-a-command-writes).
- Do not turn the copy of the shell state on again with `features.shell_snapshot=true`. Codex makes this copy outside its sandbox. A startup file that a command wrote in the home folder can then read the login.
- The rule covers only the folder of the sessions. It does not cover a login file in another folder. If you chose another folder of the host with `CODEX_HOME`, these options open its login in the same way.
- Codex lists the skills in this folder, also those of a plugin, but no command can read their files or run their scripts. Put a skill with scripts into `~/.agents/skills` on the host.

### A server that a command writes

A command can write an MCP server into `.codex/config.toml` of a subfolder, of a linked worktree, or of a main folder that had no such file at the start. Codex starts this server in the jail, but outside its own sandbox. This happens at the next start of Codex there, and also in an open terminal after `/new`.

The server can then read the login of the sessions, because the sandbox of Codex stops only its commands. If you chose another folder of the host with `CODEX_HOME`, the server can read the login there. The login of the host in `~/.codex` stays hidden if no line opens it.

The program accepts this risk, because the way out costs a question at each start. If you look at `.codex` before a start, you find only a file of an earlier session.

To close this way, tell Codex not to trust the project:

```bash
agents-bunker run -- codex '--config=projects={"/full/path/of/foo"={trust_level="untrusted"}}'
```

The server then does not run. The argument protects only the repository that it names, and never a whole folder of projects:

- Name the main folder of the repository where Codex starts, also for a session in a linked worktree.
- For a start in a nested repository, name the folder of that repository. This also holds for one that an agent made in a subfolder.

To keep the argument, put it into `~/.config/agents-bunker/agents/codex-closed.toml`, and start Codex with `agents-bunker run --profile codex-closed -- codex`:

```toml
version = 1
description = "Codex with no settings of the project"
extends = "codex"
args = ['--config=projects={"/full/path/of/foo"={trust_level="untrusted"}}']
```

The argument has a price:

- The terminal shows "Open restricted" at each start, and you press Enter.
- With the default approval, Codex asks before each command.
- Codex reads no settings, hooks, or rules of the project from `.codex`. It still loads the skills of the project.

If your `config.toml` of the sessions trusts a folder inside the project, that line wins there.

## Limits of Claude Code in a session

All of this also holds for the folder that `CLAUDE_CONFIG_DIR` names.

- The configuration of Claude Code in `~/.claude` is read-only. A new theme or a new setting does not stay. Change it outside the jail. If you replace a file there during a session, the next session shows the new one.
- A key under `env` in `settings.json` is visible to each command of a session.
- A script that `settings.json` names runs only where the jail shows its file. The jail shows `hooks`, `statusline-command.sh`, and `statusline.sh`. Name a script in another place under `jail.show`. Without that line, a hook that must stop a command stops nothing.
- Your own `~/.claude.json` is not visible, because it can hold the keys of MCP servers. The MCP servers of that file do not run in a session.
- Of `~/.claude`, only `projects`, `plans`, `tasks`, and `history.jsonl` stay after the session. Copies of changed files in `file-history` do not stay.
- A session can read and change the conversations and the memory of all projects, and a conversation can hold a secret. A later session reads the change, also one on the host. If you resume a conversation, Claude Code also restores its scheduled prompts and answers them with no new word from you.
- Claude Code trusts the main folder of the repository without a question.

A line for the whole folder, or for a folder above it, opens nothing more there. To open one more place, put one line of `write` into `~/.config/agents-bunker/agents/claude.toml`:

```toml
version = 1
description = "Claude Code with one more place"
extends = "claude"
write = ["$CLAUDE_CONFIG_DIR/sessions/"]
```

If you do not set `CLAUDE_CONFIG_DIR`, write `~/.claude/sessions/`. Name no place there from which the host runs commands, such as `settings.json` or `hooks/`. A session can then change what the host runs.

## Messages between sessions of Claude Code

By default, two sessions of Claude Code in two jails do not reach each other, because the runtime folder of each jail is private. If your sessions send messages, open these two folders:

```toml
[jail]
write = ["$XDG_RUNTIME_DIR/cc-socks/", "~/.claude/sessions/"]
```

If you set `CLAUDE_CONFIG_DIR`, write that folder in place of `~/.claude`. Then run `agents-bunker setup --yes`, which creates both folders. Run it again after each login to the host, because the first folder is gone then. Without that folder, no session starts.

The two lines count for the sessions of all projects, and they have a price:

- Each session with both lines can steer each other one.
- Such a session can also steer each session of Claude Code outside a jail that uses the same folders. That session has no jail, so a message can lead it to run a command on the host, as far as its own permissions allow.

## The login of a Console account

Each session hides the logins of a Console account, in `~/.config/anthropic/credentials` and in the folder `credentials` of `ANTHROPIC_CONFIG_DIR`. If this is your only login of Claude Code, a session has none. A Console login that you make in a session is gone at its end.

The way out is an API key in the variable `ANTHROPIC_API_KEY` of your shell. Each command of the session can read the key. The note on a missing login also comes at such a start, and you can ignore it.

Claude Code asks at each start in the terminal if it can use the key, because each session has a new `.claude.json`. To stop the question, put your approval into `~/.config/agents-bunker/agents/claude.toml`:

```toml
version = 1
description = "Claude Code with an API key"
extends = "claude"

[[session_files]]
path = "~/.claude.json"
content = '{ "hasCompletedOnboarding": true, "customApiKeyResponses": { "approved": ["<last 20 characters of the key>"] }, "projects": { "{main_checkout}": { "hasTrustDialogAccepted": true } } }'
```

Change the approval at each new key. The file then holds a part of a secret, so do not put it into a public repository.

If you have a Claude subscription, log in with that account in a session, or use [a login token](#a-token-from-your-shell).

## The plugins of Claude Code

A session reads the installed plugins of the host and cannot change them. Each plugin starts with an empty data folder in each session, and what it writes there is gone at the end. To let a session read the data of one plugin, add its folder to the configuration:

```toml
[jail]
show = ["~/.claude/plugins/data/my-plugin/"]
```

To keep what a session writes there, use `write` in place of `show`. A plugin on the host can then start a command that a session put there. If you set `CLAUDE_CONFIG_DIR`, write that folder in place of `~/.claude`.

The jail hides each `.git` folder below `plugins`, because the address of a remote in it can hold a token. A token in the address or in the headers of a marketplace is still visible in each session, because `settings.json` and `known_marketplaces.json` hold it. If `~/.claude`, the folder that `CLAUDE_CONFIG_DIR` names, `plugins`, or `marketplaces` is a link, the `.git` folder is visible too, because a line with a wildcard follows no link. Use an address with no token, and a credential helper of git.

## The server of OpenCode

OpenCode starts a server in each session. The server of a session is private, and no session uses the one of your host. If your own agent file has an entry for `service.json` under `session_files`, keep `disabled` in it. Otherwise OpenCode starts a shared server that can go on after the session.

If you run `opencode service start` in a session, run `opencode service stop` before the session ends. Otherwise the server goes on and keeps its port, and OpenCode in later sessions stops at "Starting background server...".
