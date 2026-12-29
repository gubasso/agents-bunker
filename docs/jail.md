# The jail

`agents-bunker run -- <command>` starts a command that sees only the allowed paths. The jail is the closed view in which the command runs. A session is one such run, from the start of the command to its end.

## What the host needs

- `bwrap` from bubblewrap 0.10.0 or later, on the `PATH`. The Nix package brings it.
- `git`, on the `PATH`.
- A kernel that lets a user create user namespaces. A user namespace gives a program a view of its own without root.
- A kernel with seccomp filters. Such a filter refuses named system calls to a program.

If the jail cannot start, the program exits with 70, names the cause, and runs nothing. This also happens in these cases:

- `HOME` is not set, is a relative path, or names no folder.
- A folder of `jail.projects` does not exist, or a file is in its place. The default is `~/Projects`. Put a folder there, or change `jail.projects`.
- A file is in the place of a folder of `jail.protected`, or of a folder above it.
- A path of `jail.read_only` starts with a variable that is set and names no folder.

## What a session sees

- The programs and the system files of the host are read-only, such as `/usr`, `/etc`, `/var`, `/opt`, and `/nix`.
- The home folder, `/tmp`, `/run`, and the runtime folder are empty and private. What the command writes there is gone after the session.
- The folders of `jail.projects` are read-only. The folder in which the session starts is writable.
- The configuration of git is read-only. It is `~/.gitconfig` and, in `~/.config/git`, the parts `config`, `ignore`, `attributes`, `hooks`, and `allowed_signers`. Where one of these files is a link, the file behind it is read-only too. Nothing else of that folder is visible, such as the login file `credentials`. `~/.git-credentials` is not visible either. Git ignores a missing included file with no message. If your `config` includes a file of that folder, for example one with another user name for work, a commit in a session can get the wrong author. Name such a file under `jail.read_only`. If it is a link, name its target too.
- If `~/.config/git` is a link into a folder that the session sees, each file of the git folder is visible and read-only.
- The configuration of `agents-bunker` is read-only. A change of it applies to the next session.
- The sockets of ssh-agent, gpg-agent, D-Bus, X11, and Wayland are closed, and the variables that name them are gone.

`agents-bunker doctor config` runs on both sides and names each error of the configuration.

## Open and close paths

These keys of `~/.config/agents-bunker/config.toml` change the view:

| Key              | Effect                                                                                |
| ---------------- | ------------------------------------------------------------------------------------- |
| `jail.read_only` | Shows a path read-only                                                                |
| `jail.writable`  | Shows a path writable                                                                 |
| `jail.protected` | Keeps a folder read-only inside a writable one                                        |
| `jail.masked`    | Shows a folder empty and private, except for the parts that `keep` names              |
| `jail.hidden`    | Hides a path, also inside an open folder                                              |
| `agents`         | Opens the paths of each named [agent file](./agents.md)                               |

For example:

```toml
version = 1

[jail]
read_only = ["~/Documents/manuals"]
writable = ["~/.cache/my-tool"]
hidden = ["~/Projects/private"]
masked = [{ path = "~/.my-tool", keep = ["history"] }]
```

A listed link stays a link. If it leads to a place that the session does not see, name that place in the list too. For example, a program in a Nix profile of the home folder needs each link of the profile in `jail.read_only`.

When two lists name the same path, the stricter one wins. A hidden path wins over each other list.

The program creates a missing folder of `jail.protected`, a missing masked folder in a visible place, and each missing part of `keep`. It skips a missing path of `jail.read_only`. If that path starts with a variable, the folder of the variable must exist, or the start stops. A missing path of `jail.writable` stops the start too. `agents-bunker setup --yes` creates each missing writable path. If a session can change a link on the way to such a path, it skips that path and prints a line. Put a folder in the place of the link, or take the path out of its list.

Where a path of `jail.read_only` is a link, the session shows the link and not the file behind it. Name the target too. Where a path of `jail.writable`, a part of `keep`, or a variable alone such as `$MY_TOOL_HOME` names a link, the session also opens the place behind it. If a command in the session can change the link, the start stops with exit code 78. The same holds for a folder of `jail.projects`. The message names the link, its real place, and the line to change. First make sure that the link leads to the right place.

A path can start with a variable. One that is not set adds nothing, except `$XDG_CONFIG_HOME`, `$XDG_DATA_HOME`, `$XDG_STATE_HOME`, and `$XDG_CACHE_HOME`. These four then have their usual defaults, such as `~/.cache`. A relative path in a variable is an error.

When a path of `jail.hidden` does not exist at the start, the session starts, and nothing is hidden there. The program prints a line that names the path.

A writable folder can hold a closed path, which is a path that is read-only, masked, or hidden. A folder of `jail.projects` in it is closed too. The folders that lead to it stay in place, with these effects:

- A rename out of such a folder or into it fails. `mv` still works for a file, because it copies the file. `git mv` and `git worktree move` fail there.
- `git worktree remove` fails for a worktree with a folder of `jail.projects` inside. A `git checkout` fails where it removes a folder above one.
- If a part of the closed path is a symbolic link inside the writable folder, the start stops with exit code 78. Name the real path in the list.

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
- A list that opens paths, such as `jail.read_only`, names one of them, and the file exists.

Move the file out of the visible folder, or take it out of the list. To hide the file alone is not enough, because a program of the host can replace it.

## Variables

The command gets the variables of your shell, except the ones that name a closed socket.

- `jail.remove_env` lists variables that do not reach the command.
- `jail.env` sets variables for each session.
- `projects."<folder>".env` sets variables for the sessions of one project and of its linked worktrees.

A checkout with a separate git folder is its own project, and so is each linked worktree of it. The same holds for a checkout whose git folder does not name it back, for example after you moved a linked worktree. `git worktree repair` corrects that.

In the name of such a table, the program resolves only the links of a folder of `jail.projects` and of the folders above it. With another link in its name, a table `projects."<folder>"` has no effect, with all its entries, also where no session can change the link. For example, `~/work` is a link to `/data/projects`, and `jail.projects` lists only `/data/projects`. Then `~/work/foo` names no table, and `/data/projects/foo` works. Where `jail.projects` lists `~/work`, both names work.

If two tables name the same folder, neither has an effect, with all their entries. Join them into one table.

The real path of the project works too. That is the output of `realpath .` in its main checkout. For a project with no main checkout, such as a bare repository with worktrees, `context.project` of `agents-bunker config list --json` names the folder. `agents-bunker doctor config` names each table with no effect. `agents-bunker config list` in the folder shows the values in use.

A variable of the configuration wins over the same variable of your shell.

A secret that your shell holds reaches the agent. If a variable holds a secret, name it in `jail.remove_env`:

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

When the terminal closes, or when `agents-bunker run` gets SIGTERM or SIGHUP, the command gets the signal and has 5 seconds to end.

## The key store of the kernel

The Linux kernel can hold keys for a user. A session would share that store with your shell, so the jail closes it. The system calls `add_key`, `request_key`, and `keyctl` fail there with `Function not implemented`.

A tool that keeps its keys there does not work in a session. Examples are `keyctl`, and Kerberos with a ticket cache of the type `KEYRING`.

The jail knows the 64-bit and the 32-bit form of a program on x86_64 and aarch64, and the x32 form on x86_64. A program in another form does not run. No test of this ran on aarch64, neither in its 64-bit form nor in its 32-bit form.

## Accepted risks

Each of these risks stays open on purpose, because a stricter form makes the program harder to use.

### Shared with the host

- The jail shares the network of the host. A command reaches the internet and each port of `127.0.0.1`. The reason is that agents, package managers, and development servers need the network. Give each local service that runs code its own login.
- The jail shows the process table of the host. A command sees the name and the arguments of each process, so put no secret into a command line. It can open nothing of a process outside its jail: not the variables, the memory, the root folder, the current folder, or an open file. A process that a command leaves behind can go on after the session. The reason is that tools find and watch processes by their number.
- `/etc`, `/var`, `/opt`, and `/nix` show each file there that your user can read. The reason is that programs need these folders. If one of these files holds a secret, hide its folder.

### Hidden and closed paths

- A program of the host can replace a hidden file during a session. The new file can then appear in the jail. Hide the folder in place of the file.
- The protection of a closed path covers the commands of its own session. An older session can still show the same folder with no such protection. It can move that folder, and so can a program of the host. A hidden file can then show at its new place, and a new entry can take the old one.
  - After you change the configuration to close a path, end the open sessions.
  - While a session runs, move no folder that holds a secret.
- A login file of git that comes later is readable until the next start in these cases. Keep both files outside each folder that a session sees.
  - You open the home folder, read-only or writable.
  - You open `~/.config` read-only, and it holds no `git` folder.
- If `~/.config` is itself a git repository that the session can write, `git status` there shows each file of the git folder outside the five parts as deleted. A session can record that. Name these files under `jail.read_only`.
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
- Keep your git settings, and each file that they name, outside the folders that a session can write. You can also list such a file under `jail.read_only`.
- Do not make the home folder writable.

### Links into a project

Where a path of the configuration or of a catalog file leads through a link into a project, a session in that project can lead the path to another folder. A read of the program that gives only a name, or a yes or no, can also follow a link of a session. The reason is that you can keep your configuration in a project, such as a repository of dotfiles. Name the real place in the configuration where this matters.

Where a folder of `jail.projects` is behind a link that a session can change, the start stops. In two cases, a later session can still read private files, or get the variables of another project:

- A session already runs when you add the link.
- A session changed the link before you added the folder.

### Sockets

The jail closes a socket file that a removed variable names. If the variable names a link to nothing in a folder that the session sees, a socket that comes to that place later is open. If that is the socket of an SSH agent, a command can use its keys.

An abstract socket has a name and no file, so no closed path guards it. An X server can have one. The jail closes each abstract socket that a process outside made, with three limits:

- A kernel older than Linux 6.12 cannot do it. The session then starts, and that way stays open.
- A service that a client reaches only over such a socket does not work in a session.
- A `bwrap` with the setuid bit is not proven. Where such a `bwrap` does not start, use one without that bit.
