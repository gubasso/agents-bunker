# The jail

`agents-bunker run -- <command>` starts a command that sees only the allowed paths. The jail is the closed view in which the command runs. A session is one such run, from the start of the command to its end.

## What the host needs

- `bwrap` from bubblewrap 0.12.0 or later, on the `PATH`. The Nix package brings it. An older one can follow a planted link while it builds the jail. A distribution can carry the repair for CVE-2026-87766 under an older number. The program refuses that package too.
- `git`, on the `PATH`.
- `sh`, and `timeout` from coreutils, on the `PATH`. Only [a `command` under `logins`](./agents.md#a-token-from-a-file-or-a-command) needs them.
- A kernel that lets a user create user namespaces. A user namespace gives a program a view of its own without root.
- A kernel with seccomp filters. Such a filter refuses named system calls to a program.
- Linux 6.12 or later with Landlock on. Landlock is the part of the kernel that keeps the signals of a session inside it. With an older kernel or with Landlock off, set [`jail.processes`](#signals) to `manage`. A session there can end each of your programs and reach the abstract sockets of the host.

If the jail cannot start, the program exits with 70, names the cause, and runs nothing. This also happens in these cases:

- `HOME` is not set, is a relative path, or names no folder.
- A folder of `jail.projects` does not exist, or a file is in its place. The default is `~/Projects`. Put a folder there, or change `jail.projects`.
- A file is in the place of a folder of `jail.protected`, or of a folder above it.
- A path of `jail.write` does not exist, and it is not inside a folder of `jail.projects`.
- A line of `jail.show` or `jail.write` starts with a variable that is set and names no existing folder.
- The start folder is outside `jail.projects`, and no list opens it, or a `!` line hides it.
- The kernel cannot keep the signals of a session inside it, and `jail.processes` is not `manage`.
- The command has too many arguments, because they count for the limit of `bwrap` too. Where little else counts, this is about 9000 arguments. The message of `bwrap` names the cause.

### The folders of the program

The program has a folder `agents-bunker` below each of `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, and `XDG_STATE_HOME`. A session protects only the three folders that its own variables name. Start each session, and each gateway with `agents-bunker gateway run`, with the values of the setup. Set none of these variables for a single project. With another value, a line for a whole folder, such as `~/` or `~/.local/`, can open such a folder of the gateway or of another session.

If the data folder or the state folder is in a folder of `jail.projects`, also through a link, the start stops with exit code 78. Set the variable to a folder outside the projects folders, or unset it. The default places `~/.local/share` and `~/.local/state` stop nothing for this reason.

## What a session sees

- The programs and the system files of the host are read-only, such as `/usr`, `/etc`, `/var`, `/opt`, and `/nix`. The [stored dumps and the stored journal](#stored-dumps-and-the-journal) are hidden.
- The home folder, `/tmp`, `/run`, and the runtime folder are empty and private. What the command writes there is gone after the session.
- The folders of `jail.projects` are read-only, except for the repository of the start folder and a few other places. [Projects](./projects.md) lists them.
- The configuration of git is read-only. It is `~/.gitconfig` and, in `~/.config/git`, the parts `config`, `ignore`, `attributes`, `hooks`, and `allowed_signers`. Where one of these files is a link, the file behind it is read-only too. Nothing else of that folder is visible, such as the login file `credentials`. `~/.git-credentials` is not visible either. Git ignores a missing included file with no message. If your `config` includes a file of that folder, for example one with another user name for work, a commit in a session can get the wrong author. Name such a file under `jail.show`. If it is a link, name its target too.
- If `~/.config/git` is a link into a folder that the session sees, each file of the git folder is visible and read-only.
- The configuration of `agents-bunker` is read-only. A change of it applies to the next session.
- The sockets of ssh-agent, gpg-agent, D-Bus, X11, and Wayland are closed, and the variables that name them are gone.

`agents-bunker doctor config` runs on both sides and names each error of the configuration.

### Look at a session

Two commands show what a session can reach:

- `agents-bunker run -- findmnt` lists the mounts of the session with their access.
- `agents-bunker run -- bash` starts a shell in which you can look around.

Both start with no agent file, except those under `agents`. So they do not show what only another agent file opens or closes.

A line of `findmnt` with the source `tmpfs` and no path in brackets is usually a private folder of the session. A hidden folder is such an empty folder, also where the line says `rw`. The surest look at one path is `ls -l` in the session. A hidden file has the size 0 there.

### Stored dumps and the journal

A dump is a copy of the memory of a program that crashed, and it can hold a login or a key. Each session hides the folders in which a host stores dumps: `/var/lib/systemd/coredump`, `/var/crash`, and `/var/spool/abrt`. No line opens them. This protects the dumps from sessions only. They stay on the host, and every other program of your user can still read the ones that you can read.

Each session also hides the stored journal, `/var/log/journal`. So a command cannot read the journal, for example to look into a failure of a service. To open it for each session, add this line:

```toml
[jail]
show = ["/var/log/journal/"]
```

- A line for a folder above, such as `/var/`, opens the journal too.
- Where the host keeps its journal in memory, the line is `/run/log/journal/`.
- Where `/var/log/journal` is a link, name the real folder.
- A line for `/var/log/journal` counts only under `jail.show`. It opens nothing under `jail.write` alone, in an agent file, or in a tool file.

A session can then read there all that your user can read. That is what your programs wrote and the variables of a program that crashed, which can hold a login. On some hosts, it is the log of the whole host.

## Open and close paths

Two lists in `~/.config/agents-bunker/config.toml` change the view. `jail.show` lets a session read a path, and `jail.write` lets it write there too. This example shows a folder, hides a part of it and each `.key` file, and opens a folder for writing with one read-only file in it:

```toml
version = 1

[jail]
show = ["~/.config/tool/", "!~/.config/tool/secrets/", "!*.key"]
write = ["~/work/", "!~/work/run.sh"]
```

The lines have the syntax of `.gitignore`, but they mean the reverse. A line opens what it matches, and a line that starts with `!` closes it.

- A `!` line of `jail.show` hides a path, also in a folder that `jail.write` opens.
- A `!` line of `jail.write` keeps a path read-only, also in the project of the session.
- In each list, the last line that matches wins, so the order of the lines counts.
- If a program of the host replaces a single file that a line of `show` names, each open session can keep the old state of the file until it ends.

`jail.protected` keeps a folder read-only inside a writable one, and creates it if it is missing. It wins over each line and over the repository of the session. A session that starts in such a folder can only read there. A hidden place in it stays hidden. To write there, take the folder out of `jail.protected`, or name a narrower one.

One limit concerns a link in a protected folder below a folder that a line of `write` opens. No session can change this link, but the program can treat it as one that a session can change. The start then stops with exit code 78, or `setup` skips the path. Move the link, or take the line out.

The places of the program itself are the exception. A [folder of the sessions](./agents.md#a-folder-for-the-sessions) of an agent stays writable below a protected folder. To make it read-only, name that folder itself.

`agents` opens the paths of each named [agent file](./agents.md). An agent file and a tool file have the same two lists, with the names `show` and `write`.

### The form of a line

| Form                   | What it matches                                                                  |
| ---------------------- | -------------------------------------------------------------------------------- |
| `~/a`, `/a`, `$NAME/a` | One place, from the home folder, the root, or the folder of a variable           |
| `a`, `*.key`           | A name at each depth                                                             |
| `**/docs/a.key`        | A path at each depth                                                             |
| `a/`                   | A folder only. With no wildcard, a link to a folder counts too                   |
| `*`, `?`, `[abc]`      | Any run of characters, one byte, or one byte of these, inside one path segment   |
| `**`                   | Any number of folders, also none                                                 |
| `\`                    | The next character as it is, and `\\` is the character `\` itself                |

A character outside ASCII, such as `é`, has more than one byte. So one `?` or `[...]` never matches it, and `[!a]` does not match it either. Use `*` for such a character.

A line that matches at each depth acts only in the folders that another line of the same file opens from a start, such as `~/work/`. In the configuration, it also acts in the folders of `jail.projects`. So `*.md` alone opens nothing, and `!*.key` hides nothing in a folder that only a shipped agent file or tool file opens. The reason is that a line such as `!*.pem` can otherwise hide the certificates that a tool needs. To hide a file there, write the line with a start, such as `!~/.tool/**/*.key`.

Begin each line of `write` with a folder, such as `~/logs/*.log`. A line that begins with a wildcard or a plain name matches in each folder in which it acts.

A wrong line stops the start with exit code 78. For a line such as `docs/a.key`, the message shows the two correct forms. A `\` with no character after it in its part of the path is wrong too. From the first wildcard of a line on, a brace is wrong together with `[` or `\\`. For a line with no start, this part is the whole line. Write `?` or `*` for the brace there. A `[` that starts no valid `[...]`, such as in `*.k[ey`, is wrong too. Write `\[` for the character itself.

To see how many paths each line matches, run `agents-bunker doctor jail`. It warns about a line that matches nothing.

A line of `jail.write` can open more projects. This example opens each workspace except those in one folder:

```toml
[jail]
write = ["~/Projects/**/*.ws/", "!~/Projects/work/"]
```

The search for the matches of such a line enters no `.git`, `node_modules`, `target`, or `.direnv` folder, and no folder that it cannot read. Below a folder of `jail.projects`, a line of `jail.write` opens nothing behind a symbolic link. The same holds for `write` of a catalog file, and neither the program nor `setup` creates something there. `setup` names the link.

### More than one file

The program reads the configuration and each catalog file by itself. If one of them closes a path, the path is closed.

- A line of the configuration can open a place in a folder that a catalog file closes. It must name the place with no wildcard, such as one hook script. The same holds for [an own agent file](./agents.md#write-an-agent-file) that extends the catalog file. A line of `write` in each other catalog file opens nothing there that the closing file only shows.
- If a line of `show` names a place with no wildcard, the place stays read-only inside a writable folder. Only a line of `write` in the same file that matches the place opens it. So a line of `jail.write` changes nothing for a place that a catalog file shows in this way. An own copy of the catalog file opens it, and so does an own agent file that extends it.
- An own agent file can open a folder for writing around a place that the extended file shows. If that place does not exist yet, a session can create it and write there.
- What the program itself hides or protects wins over each line. A line with a wildcard, such as `~/secrets/*`, never opens a file with a secret that the program hides. A line that names the file itself stops the start.

### Hide a folder in place of a file

Hide a folder, and never a link to one, in place of a file. A hidden folder is empty in the session, except for what a later line opens. It also hides each file that comes later. A hidden file in an open folder is an empty file that no command can read, change, or remove. This has limits:

- The program looks for the matches only once, at the start. A new file that matches a `!` line is readable until the next session. The same holds for a hidden file that a program of the host replaces.
- If another session moves a folder during this search, the program can miss a file in it.
- A second hard link of a hidden file at another visible path still shows the content. Add a `!` line for that path too, or keep no hard link to a secret.
- The removal of a folder with a hidden file fails.
- A move into another writable folder copies the folder with an empty file in place of the hidden one. The content stays at the old place, so nothing is lost.
- If the hidden files, the protected paths, the other files in an open folder of a [secret file](#a-secret-file), and the variables of the session are together more than `bwrap` can take, the start stops with exit code 78. In a session with 165 variables, about 2750 hidden files fit, and one less for each more variable. The program protects about five places in each repository of an open folder, except in one inside another checkout. So about 550 repositories fit where the session has 162 variables and hides no file. Hidden files make this number smaller. There are four ways out. Hide a folder in place of its files, use a narrower line of `write`, set fewer variables, or delete or move what does not belong in the fullest folder. The message names the folder that directly holds the most of these files and folders. It does not count what the program protects by itself, such as the hooks of a repository. The lines can be in the configuration or in an own copy of the catalog file.

A later line shows the files of one folder again. This example hides each `.key` file, except those in a folder `testdata`:

```toml
[jail]
show = ["!*.key", "testdata/"]
```

Git sees a hidden file that it tracks as changed, and the files of a hidden folder as deleted. A session can commit that, and a later merge brings it to the host. The content stays readable in the history of the repository. Take such files out of git first, or show them with a later line.

A `!` line searches `.git` too. With the line `!*.key`, git reports a branch with a name such as `x.key` as broken, because the branch is a file in `.git`. The later line `.git/` shows it again.

If the program cannot see the whole content of a folder during the search for a `!` line, it closes the whole folder. The session starts, and one warning names the number of these folders, the first one, and the reason. The program closes them because a session can take a right away and give it back later. To open such a folder, give yourself the right to list it and to enter it before the start.

### A missing path

- The program skips a missing path of `jail.show`.
- A missing path of `jail.write` stops the start with exit code 70, except inside a folder of `jail.projects`. `agents-bunker setup --yes` creates it. A line that ends in `/` gives a folder, and each other line gives a file. If a session can change a link on the way to such a path, or if a link there leads to nothing, `setup` skips that path and prints a line.
- If a `!` line with no wildcard names a missing path, the session starts, and nothing is closed there. The program prints a line that names the path. If a hidden folder does not exist yet, create it first. Otherwise a later one can show until the next session.
- The program creates each missing path that `write` of a catalog file names with no wildcard. If a link on the way leads to nothing, the start stops with exit code 70. The message names the link and the missing place. At a path that goes through [a link below a folder of `jail.projects`](#a-link), it creates nothing. The program also creates a missing folder that a `!` line of a catalog file names where the session sees a folder of the host above it.

### A variable in a line

The program uses the value that the variable has in your shell at the start. It ignores the values of `jail.env` and `projects."<folder>".env` here.

- A variable that is not set adds nothing, so a `!` line with it hides nothing. The exceptions are `$XDG_CONFIG_HOME`, `$XDG_DATA_HOME`, `$XDG_STATE_HOME`, and `$XDG_CACHE_HOME`, which have their usual defaults, such as `~/.cache`.
- A relative path in a variable, or one with a `..` part, stops the start with exit code 78.

Write a full path, or a variable that the starting command itself sets, such as a wrapper. Do not use a variable that a loader such as direnv takes from a project. A session can change the files of the project, and the loader does not always ask again. Such a value can also change which programs start on the host, with or without `agents-bunker`.

### A link

A link of `jail.show` stays a link. If it leads to a place that the session does not see, name that place too. For example, a program in a Nix profile of the home folder needs each link of the profile in `jail.show`. If a line of `jail.write` or a variable alone, such as `$MY_TOOL_HOME`, names a link, the session also opens the place behind it.

A `!` line with no wildcard also closes the place at the end of a link. A line with a wildcard follows no link. If `!*.key` matches a link, the link stays, and a command can read the file behind it where the session sees that file.

If a command in the session can change a link on the way to a named path, the start stops with exit code 78. A named path is a folder of `jail.projects`, or a path that a line of the two lists names with no wildcard. A link beside the main checkout of the project counts too. A line of `jail.write` for a path inside `jail.projects` is the exception, because it opens nothing there. The message names the link, its real place, and the line to change. First make sure that the link leads to the right place. Then write the real place in the list, or open only the parts of the folder that do not hold the link.

Below a folder of `jail.projects`, a session can make such a link itself. So a line of `show` or `write` opens nothing behind a link that stands there, also where this session cannot change the link. This holds in the configuration and in a catalog file, and also for a line that starts outside the projects and leads into them. To open the place, name its real path. For such a line with no wildcard, the start prints one line on stderr with the path, the link, and the real place. It prints nothing where the session has the real place in another way. The same holds for a [login file that an agent file shows](./agents.md#a-visible-login). Name its real path in that field. A line of `show` still keeps the place read-only where another line opens it for writing. A folder of `jail.projects` behind such a link stops the start with exit code 78, also where this session cannot change the link. Write its real path there.

If `~/Projects` is a link, `jail.projects` holds its real place, and a line of `jail.write` goes through a second link below it, the start stops with exit code 78 where the session can change the second link. Put `~/Projects` itself into `jail.projects`, or take the line out.

If `~/.local/share` or `~/.local/state` is a link, a line of `write` such as `~/*.log` stops each start with exit code 78, because the folders of the program stand behind the link. Write the line with a folder in front of the wildcard, such as `~/logs/*.log`. The other way out is to move the folder:

1. End each open session.
2. Stop the gateway and each other program that uses the folder.
3. Move the real folder to the place of the link.

### A closed path in a writable folder

A writable folder can hold a closed path, which is a path that is read-only or hidden. A folder of `jail.projects` in it is closed too. The folders that lead to it stay in place, with these effects:

- A rename out of such a folder or into it fails. `mv` still works for a file, because it copies the file. `git mv` and `git worktree move` fail there.
- One such rename passes. It needs a hidden path that only a `!` line with no inner slash closes, such as `!*.key`. The line must act in the whole writable folder, and no line can show the path again. The path stays hidden in this session, and the next session with the same lists hides it at its new place.
- `git worktree remove` fails for a worktree with a folder of `jail.projects` inside. A `git checkout` fails where it removes a folder above one.
- If a part of the closed path is a symbolic link inside the writable folder, the start stops with exit code 78. Name the real path in the list.

The files that the program protects in each repository, such as `.git/config` and `.git/hooks`, keep no folder in its place. The next session protects them at the new place, except in [a repository inside another checkout](./projects.md#a-repository-inside-another-checkout) that has no protection.

The host and the next session trust some files and folders. If one of these does not exist, and the session could create it on the host, the start stops with exit code 78:

- `~/.config/agents-bunker`, and each catalog folder in it
- `~/.gitconfig` and `~/.config/git`
- The place behind a link that one of the five parts of `~/.config/git` is

The message says whether to create an empty file or an empty folder. A session that cannot write the folder around it starts too. In a usual session, the home folder is private, so nothing needs to exist.

Before you create an empty `~/.gitconfig`, note that `git config --global` writes into it once it exists. Without it, git writes into `~/.config/git/config` where that file exists.

Keep the two login files of git, `~/.git-credentials` and `~/.config/git/credentials`, outside each folder that a session sees. The start stops with 78 in these cases:

- A link leads one of them into such a folder.
- You open a folder that holds the git folder, such as `~/.config`, and `credentials` exists there.
- You open the home folder, and one of them exists there.
- A line with no wildcard, such as one of `jail.show`, names one of them, and the file exists.

Move the file out of the visible folder, or take it out of the list. To hide the file alone is not enough, because a program of the host can replace it.

### A secret file

The jail hides each file with a secret that the configuration names, also in a folder that a list opens. These are the `file` under [`logins`](./agents.md#a-token-from-a-file-or-a-command), the `file` of a `token` and of a `signing_key`, the `key`, and the configuration of rclone of a storage service. That last one is `$XDG_CONFIG_HOME/rclone/rclone.conf`, and `rclone_config` names a file at another place. The session sees the other files of the folder. The jail hides the file at its own place and at the place to which its link leads at the start. A file that a program of the host replaces or creates at one of these places stays hidden.

The start stops with exit code 78 in these cases:

- The session can write in the folder of the file, or in the git repository around it, also where the file does not exist yet. Move the file out of this folder or repository.
- A line with no wildcard names the file, a link to it, or the place behind its link. Take the line out of its list.
- [A link on the way to the file](#a-link-to-a-secret) stands in a place that some session can write.

Keep a secret file in a folder with few other files. Where a list opens this folder, 2000 other files fit. With 3500, the start stops with exit code 78, and the message does not name this folder.

Where the folder of the file does not exist at the start, a command can read the file that comes there later. [The accepted risks](#hidden-and-closed-paths) state this case.

### A link to a secret

Name the real place of a secret. Open no folder that holds one. This holds for each secret file that the configuration names and for each login file that an agent file hides.

If a link on the way to the file stands in a place that a session can write, each start stops with exit code 78, wherever it starts. First make sure that the link leads to the right place. Then write the real place, or move the link to a place that does not count for this stop. Such a place is outside each project, each folder that a line of `write` opens or counts for, and each folder of the sessions. The message names the link and the place to which it leads.

The cases below are rare.

- A link that stands in a project, such as a repository of dotfiles, or beside one stops each session in each project.
- A line of `write` with a wildcard counts for the whole folder before it, also where it matches nothing. With `~/*.log`, a link such as `~/.config` or `~/.claude` on the way to a secret stops each start. A `!` line makes the counted folder no smaller. Write the line with a folder in front of the wildcard, such as `~/logs/*.log`. That line does not open what `~/*.log` opened, so move the files too.
- A line of `write` with no folder in front, such as `target/` or `*.log`, counts for each folder that matches it, at any depth, also where the line does not open it. This covers the folders above the home folder too, so `home/` counts for each link in it.
- The program does not look at what a line matched for an earlier session.
- If you did not make the link, a session possibly made it. End the open sessions, look where the link leads, and remove it. Do not write its target as the real place.
- A session can turn the link, or put a real folder in its place, until you correct the path and end the open sessions. In the second case, no message comes. The sign is a service or an agent that gets a wrong login. Keep the secret outside each folder that a session can write.
- A session can also turn the link to an empty place. The next starts then find no login file of an agent and go on with no message, and the login stays readable at its real place. Correct the path, look where the login file stands now, and then end the open sessions.
- If the host points the link to a new place during a session, the new file stays hidden in the same folder. In another folder that the session sees, a command can read it until the next start.
- An earlier version that nothing names any more is not hidden where a list opens its folder. Make a leaked secret invalid at its service, because a new link does not do that.
- If you need a folder above the versions of a secret open, add a `!` line of `jail.show` for each folder that holds a version, also an earlier one. Put it below the line that opens the folder above. Name the real folder, and never a link.

## Variables

The command gets the variables of your shell, except these:

- the ones that name a closed socket
- [the login token of an agent](./agents.md#a-token-from-your-shell)
- `SSH_ASKPASS`, `SSH_ASKPASS_REQUIRE`, and `GIT_ASKPASS`, with which git and ssh start a program that asks for a login

These settings change the variables:

- `jail.remove_env` lists variables that do not reach the command.
- `jail.env` sets variables for each session.
- `projects."<folder>".env` sets variables for the sessions of one project and of its linked worktrees.

Git itself asks for no password in a session. It fails at once where it needs a login, because `GIT_ASKPASS` is empty and `GIT_TERMINAL_PROMPT` is `0`. Two values under `jail.env` change this:

- For a prompt in the terminal, set `GIT_TERMINAL_PROMPT` to `1`. The value of your shell counts too.
- For a program that gives a token with no screen, set `GIT_ASKPASS` to its path.

A checkout with a separate git folder is its own project, and so is each linked worktree of it. The same holds for a checkout whose git folder does not name it back, for example after you moved a linked worktree. `git worktree repair` corrects that.

In the name of such a table, the program resolves only the links of a folder of `jail.projects` and of the folders above it. With another link in its name, a table `projects."<folder>"` has no effect, with all its entries, also where no session can change the link. For example, `~/work` is a link to `/data/projects`, and `jail.projects` lists only `/data/projects`. Then `~/work/foo` names no table, and `/data/projects/foo` works. Where `jail.projects` lists `~/work`, both names work.

If two tables name the same folder, neither has an effect, with all their entries. Join them into one table.

The real path of the project works too. That is the output of `realpath .` in its main checkout. For a project with no main checkout, such as a bare repository with worktrees, `context.project` of `agents-bunker config list --json` names the folder. `agents-bunker doctor config` names each table with no effect. `agents-bunker config list` in the folder shows the values in use.

A variable of the configuration wins over the same variable of your shell.

The variables of your shell still count for `agents-bunker` itself, and it finds its programs, such as `bwrap` and `git`, by your `PATH`. Name no folder there that a session can write. A session could put a program into it that then runs outside the jail.

Each other secret that your shell holds reaches the agent. If a variable holds a secret, name it in `jail.remove_env`:

```toml
[jail]
remove_env = ["MY_SERVICE_TOKEN"]
```

## Open files

The command gets only stdin, stdout, and stderr from your shell. Each other file or folder that your shell holds open is closed, and no setting changes this.

So a tool cannot read the file of `agents-bunker run -- <tool> <(<command>)`. Use one of these two ways:

- Write the text to a temporary file in the project, and give the tool that file.
- Send the text to stdin: `<command> | agents-bunker run -- <tool>`.

## The terminal

An old request of the kernel, `TIOCSTI`, lets a program type into its terminal. A command could use it to type into your shell after the session. The jail closes this way, and the means depends on the kernel setting `dev.tty.legacy_tiocsti`.

- Where the setting is `0`, the kernel refuses the request. The command keeps your terminal, with its job control. On a text console, the kernel refuses each such request only from Linux 6.7.
- Where the setting is `1` or missing, the command runs in a terminal session of its own. A shell in the jail then has no job control. Ctrl-C and Ctrl-Z do not reach the program that such a shell started.

To see the setting, run `sysctl dev.tty.legacy_tiocsti`.

Ctrl-C can end a command at once, with no time to save. This holds for each command that leaves the terminal in its normal mode. An agent with a full-screen interface reads the key itself.

Where the command keeps your terminal, Ctrl-Z works as with no jail. In the normal mode of the terminal, the key stops the whole group of the command, your shell shows its prompt, and `fg` continues the command. Claude Code and Codex stop their group too. Where a command stops only itself, as `suspend` of a shell does, your shell shows no prompt.

When the terminal closes, or when `agents-bunker run` gets SIGTERM or SIGHUP, the command gets the signal and has 30 seconds to end. A session whose command ignores the signal can go on for these 30 seconds.

### A shared terminal

A session shares your terminal where the command keeps it. So a command can make another job of that terminal the foreground job and end it with the interrupt key.

### A terminal that takes commands

The jail does not cover a terminal that takes commands from the output of a program. Through such a terminal, a session can start a program on the host. These settings close the way:

- For kitty, set `allow_remote_control` to `no` or `socket-only`, and `allow_cloning` to `ask` or `no`.
- For tmux inside kitty, set `allow-passthrough` to `off`. With `on` or `all`, the output of a session also reaches kitty.
- GNU screen with support for several users possibly takes such commands too. Use its access list for the pseudo-user `:window:`.

These facts come from the public documentation of the programs and are not measured.

## Signals

A signal tells a program to end, to stop, or to do another action. A session sees each process of the host, and `jail.processes` decides to which ones a command can send a signal:

- `see`, the default: only to the processes of its own session. These can include the `agents-bunker` that started the session, so a command can still end its own session.
- `manage`: to each process of your user, on the host and in another jail.

`projects."<folder>".processes` replaces this value for one project:

```toml
[projects."~/Projects/foo"]
processes = "manage"
```

A change applies to the next session. If a session starts `agents-bunker run` again, the second command keeps the mode of the session.

With `see`, a signal to a process outside fails with `Operation not permitted`. Some tools send a signal to find out if a process still runs. A tool that takes the refusal for an ended process is then wrong. For such a tool, use `manage`.

## The key store of the kernel

The Linux kernel can hold keys for a user. A session would share that store with your shell, so the jail closes it. The system calls `add_key`, `request_key`, and `keyctl` fail there with `Function not implemented`.

A tool that keeps its keys there does not work in a session. Examples are `keyctl`, and Kerberos with a ticket cache of the type `KEYRING`.

The jail knows the 64-bit and the 32-bit form of a program on x86_64 and aarch64, and the x32 form on x86_64. A program in another form does not run. No test of this ran on aarch64, neither in its 64-bit form nor in its 32-bit form.

## Accepted risks

Each of these risks stays open on purpose, because a stricter form makes the program harder to use.

### Shared with the host

- The jail shares the network of the host. A command reaches the internet and each port of `127.0.0.1`. The reason is that agents, package managers, and development servers need the network. Give each local service that runs code its own login.
- The jail shows the process table of the host. A command sees the name and the arguments of each process, so put no secret into a command line. It can open nothing of a process outside its jail: not the variables, the memory, the root folder, the current folder, or an open file. The reason is that tools find and watch processes by their number.
- A process that a command leaves behind can go on after the session. It then keeps the private `/tmp` of the session in memory for as long as it runs. End such a process on the host, by its number.
- With `jail.processes` at `see`, a session can still end another program of your user: it can set a limit on the processor time of that program, and the kernel then ends it.
- With `jail.processes` at `manage`, a command can send a signal to each process of your user, on the host and in another jail. So it can end your other programs, for example with `pkill`, and unsaved work in them is then lost. Tell your agent to end a process by its number, and never by its name.
- `/etc`, `/var`, `/opt`, and `/nix` show each file there that your user can read, except in the [folders of the stored dumps and of the journal](#stored-dumps-and-the-journal). The reason is that programs need these folders. If one of these files holds a secret, hide its folder with a `!` line of `jail.show`.

### Hidden and closed paths

- If a folder for stored dumps or the folder of the journal, `/var/log/journal`, does not exist when a session starts, and the host creates it later, the session can see it until its next start.
- A program of the host can replace a hidden file during a session. The new file can then appear in the jail. Hide the folder in place of the file.
- Each protection of a place behind a link counts for the place at the start of the session. If the host points the link to a new place, that place can have no protection until the next start. This covers [a secret file](#a-link-to-a-secret), a path that a `!` line hides, a hidden folder of an agent, and the [folders of the stored dumps and of the journal](#stored-dumps-and-the-journal).
- The protection of a closed path covers the commands of its own session. Another session with weaker lists can still show the same folder with no such protection. It can move that folder or copy a hidden file to a new name, and a program of the host can move the folder too. A hidden file can then show at its new place, and a new entry can take the old one. So the weakest open session decides for a shared folder.
  - Keep the `!` lines in the configuration, where they hold for each session. Write each one with the folder in front, such as `!~/work/**/secrets`.
  - After you change the configuration to close a path, end the open sessions.
  - While a session runs, move no folder that holds a secret, and move no folder into a listed one. The session can see it at once.
- The agent files of two agents can have different lists. A session of the agent with the stricter lists can move a hidden file with its folder to a place that the lists of the other agent open. A later session of the other agent can then read the file. It can also write the file where its lists open that place for writing.
- You open a folder read-only, and the folder of a secret file inside it does not exist yet. An example is `~/secrets/x/jira` with `~/secrets` open and no `x` in it. A command can read a file that comes there during the session, and the next start hides it. Create the folder before the session, or keep secret files outside each opened folder.
- A login file of git that comes later is readable until the next start in these cases. Keep both files outside each folder that a session sees.
  - You open the home folder, read-only or writable.
  - You open `~/.config` read-only, and it holds no `git` folder.
  - The host points a link to the file, or a link on the way, to another folder that the session sees.
- If `~/.config` is itself a git repository that the session can write, `git status` there shows each file of the git folder outside the five parts as deleted. A session can record that. Name these files under `jail.show`.
- A program of the host can replace a git file during a session, as `git config` does. The session can show the old or the new content until its next start. A change inside `hooks` can show at once.
- If a git file, a configuration file, or a catalog file is a link into a folder that the session can write, and a program of the host replaces the file there, a command can possibly write the new file. The host or the next session then trusts it. Change such a file only while no session can write its folder.

### A git folder behind a link

If `~/.config/git` is a link into a folder that the session sees, that whole git folder is visible and read-only. The reason is that its files belong to a repository, and an absent file shows as deleted in `git status`.

- If you create `credentials` there during a session, the command can read it until the next start. End the session first, or keep the login file in another folder.
- A session edits no file of that folder. A `git checkout` or a `git pull` that changes one of its files fails, and it can stop half way.

To change these files, use one of two ways:

- Edit them in a linked worktree of the repository, which has its own copy. Look at the changes of the session, and then merge them outside a session.
- Where the folder is the root of its repository, a session that starts in the root can only read. A session that starts in a subfolder can write in that subfolder. Change the files outside a session.

### Files that the host trusts later

The host can later start or trust a file that a session wrote. Examples are a build script of the project and a file that a setting of git names, such as an included one. A start file of your shell, such as `~/.bashrc`, is one too, where a session can write its real place. That happens in a writable home folder, or behind a link. A program that a session put into a folder of the `PATH` can also start outside the jail, by `agents-bunker` or by you. The reason is that an agent must write in the project. The program reads no git setting to find such a file.

Two cases concern your git settings. Where a link in your git folder leads to a folder, a session can change a file behind a further link in that folder. In a writable home folder, a command can possibly also replace `~/.config` with the git settings in it. That needs an `AGENTS_BUNKER_CONFIG_FILE` that names a file in another place, and a configuration folder with no file.

- Look at the changes of a session before the host uses them.
- Keep each folder that a session can write, and each relative folder such as `.`, out of the `PATH` of your shell.
- Keep your git settings, and each file that they name, outside the folders that a session can write. You can also list such a file under `jail.show`.
- Do not make the home folder writable.

### Links into a project

Where a path of the configuration or of a catalog file leads through a link into a project, a session in that project can lead the path to another folder. A line of `show` or `write` opens nothing behind a link that stands in a project. A read of the program that gives only a name, or a yes or no, can also follow a link of a session. The reason is that you can keep your configuration in a project, such as a repository of dotfiles. Name the real place in the configuration where this matters.

Where a folder of `jail.projects` is behind a link that a session can change, the start stops. In two cases, a later session can still read private files, or get the variables of another project. Both need a link that is not below a folder of `jail.projects`:

- A session already runs when you add the link.
- A session changed the link before you added the folder.

### Sockets

The jail closes a socket file that a removed variable names. If the variable names a link to nothing in a folder that the session sees, a socket that comes to that place later is open. If that is the socket of an SSH agent, a command can use its keys.

An abstract socket has a name and no file, so no closed path guards it. An X server can have one. The jail closes each abstract socket that a process outside made, with three limits:

- A kernel older than Linux 6.12, or one with Landlock off, cannot do it. A session then starts only with `jail.processes` at `manage`, and that way stays open.
- A service that a client reaches only over such a socket does not work in a session.
- A `bwrap` with the setuid bit is not proven. Where such a `bwrap` does not start, use one without that bit.

A session can also connect to each other socket file that a program of the host keeps in a folder that the session sees. This holds in a read-only folder too, such as another project. Hide the folder of such a socket with a `!` line of `jail.show`.
