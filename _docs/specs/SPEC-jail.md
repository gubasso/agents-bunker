# Jail Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`jail:unlisted-path-is-absent` — A path that no list names is absent](#jailunlisted-path-is-absent--a-path-that-no-list-names-is-absent)
  - [`jail:run-returns-the-status-of-the-command` — Run returns the status of the command](#jailrun-returns-the-status-of-the-command--run-returns-the-status-of-the-command)
  - [`jail:failed-start-runs-nothing` — A failed start runs nothing](#jailfailed-start-runs-nothing--a-failed-start-runs-nothing)
  - [`jail:stop-signal-reaches-the-command` — A stop signal reaches the command](#jailstop-signal-reaches-the-command--a-stop-signal-reaches-the-command)
  - [`jail:run-inside-the-jail-runs-as-is` — Run inside the jail runs the command as it is](#jailrun-inside-the-jail-runs-as-is--run-inside-the-jail-runs-the-command-as-it-is)
  - [`jail:two-marks-prove-the-jail` — Two marks prove the jail](#jailtwo-marks-prove-the-jail--two-marks-prove-the-jail)
  - [`jail:layout-has-safe-defaults` — The default layout is safe](#jaillayout-has-safe-defaults--the-default-layout-is-safe)
  - [`jail:user-extends-the-layout` — The configuration extends the layout](#jailuser-extends-the-layout--the-configuration-extends-the-layout)
  - [`jail:missing-path-is-handled-by-its-kind` — A missing path is handled by its kind](#jailmissing-path-is-handled-by-its-kind--a-missing-path-is-handled-by-its-kind)
  - [`jail:links-stay-links` — A symbolic link stays a link](#jaillinks-stay-links--a-symbolic-link-stays-a-link)
  - [`jail:read-only-inside-writable` — A folder can be read-only inside a writable one](#jailread-only-inside-writable--a-folder-can-be-read-only-inside-a-writable-one)
  - [`jail:variables-can-name-folders` — A variable can name a folder](#jailvariables-can-name-folders--a-variable-can-name-a-folder)
  - [`jail:masked-folder-keeps-named-parts` — A masked folder keeps only its named parts](#jailmasked-folder-keeps-named-parts--a-masked-folder-keeps-only-its-named-parts)
  - [`jail:host-sockets-are-closed` — The sockets of the desktop and the key agents are closed](#jailhost-sockets-are-closed--the-sockets-of-the-desktop-and-the-key-agents-are-closed)
  - [`jail:network-and-processes-are-shared` — The network and the process table are those of the host](#jailnetwork-and-processes-are-shared--the-network-and-the-process-table-are-those-of-the-host)
  - [`jail:jail-ends-with-its-parent` — The jail ends with its parent](#jailjail-ends-with-its-parent--the-jail-ends-with-its-parent)
  - [`jail:configuration-sets-variables` — The configuration sets variables in the jail](#jailconfiguration-sets-variables--the-configuration-sets-variables-in-the-jail)
  - [`jail:variables-of-the-caller-pass` — The variables of the caller pass](#jailvariables-of-the-caller-pass--the-variables-of-the-caller-pass)

<!--TOC-->

## Purpose

What a command sees and shares when `agents-bunker run` starts it: files, variables, processes, and network. Which project folders it can write belongs to `SPEC-write-set.md`, and what one agent needs belongs to `SPEC-agents.md`. The command, the marks, and the configuration keys are in [the interface contract](./SPEC-jail/interface-contract.md).

## Requirements

### `jail:unlisted-path-is-absent` — A path that no list names is absent

The jail MUST show only the paths that the configuration, the used catalog files, and the default layout name. The command gets stdin, stdout, and stderr of the caller, and no other open file or folder of the caller. No setting changes this. The pipe of `agents:token-variable-is-handed-over` comes from the program and stays open. The user documentation says that a tool cannot read the file of `agents-bunker run -- <tool> <(<command>)`. It names two other ways: a temporary file in the project, and a pipe to stdin.

#### Scenario: A key file of the user

- GIVEN `~/.ssh/id_ed25519` exists, and no list names it
- WHEN a command in the jail runs `ls ~/.ssh`
- THEN it fails with "No such file or directory"

#### Scenario: A file and a folder that the caller opened

- GIVEN no list names `~/private`, and the caller holds that folder and the file `~/private/note` open
- WHEN the caller runs `agents-bunker run -- <command>`, and the command reads the note through each of the two numbers
- THEN both reads fail, and a line that the caller sends to stdin reaches the command

Verify: `cargo nextest run --test acceptance -E 'test(=jail::unlisted_path_is_absent)'`

### `jail:run-returns-the-status-of-the-command` — Run returns the status of the command

When the command in the jail ends, `agents-bunker run` MUST exit with the status of that command. It exits with 127 when the command does not exist, with 126 when it is not executable, and with 128 plus the number of the signal when a signal ended the command. The command starts in the folder of its caller.

#### Scenario: A failing test suite

- GIVEN a command that exits with 3
- WHEN the user runs `agents-bunker run -- <command>`
- THEN the exit code is 3

Verify: `cargo nextest run --test acceptance -E 'test(=jail::run_returns_the_status_of_the_command)'`

### `jail:failed-start-runs-nothing` — A failed start runs nothing

If the jail cannot start, then `agents-bunker run` MUST exit with 70, name the cause, and leave the command unstarted. Where a program that the jail needs is missing or too old, stderr names that program and the oldest version that works. Where a `bwrap` with the setuid bit does not start, stderr names that bit as a possible cause. The start also stops where `HOME` is unset or names no folder, or where a folder of `jail.projects` does not exist, and stderr names it. A relative path in `HOME` counts as no folder, also where a list names `HOME`.

#### Scenario: User namespaces are off

- GIVEN the kernel refuses user namespaces
- WHEN the user runs `agents-bunker run -- touch ran` in a project
- THEN the exit code is 70, stderr names user namespaces, and the project holds no file `ran`

#### Scenario: A part of the host is old or missing

- GIVEN the `bwrap` of the host reports version 0.8.0, `HOME` names no folder, or a folder of `jail.projects` does not exist
- WHEN the user runs `agents-bunker run -- touch ran` in a project
- THEN the exit code is 70, stderr names `bwrap` with the oldest version that works, `HOME`, or that folder, and the project holds no file `ran`

Verify: `cargo nextest run --test acceptance -E 'test(=jail::failed_start_runs_nothing)'`

### `jail:stop-signal-reaches-the-command` — A stop signal reaches the command

When `agents-bunker run` receives SIGTERM or SIGHUP, or its terminal closes, the program MUST pass the signal to the command, and end the command when it still runs 5 seconds later. A closed terminal counts as SIGHUP.

#### Scenario: A command saves its state

- GIVEN a command in the jail saves its state when it receives SIGTERM
- WHEN SIGTERM reaches `agents-bunker run`
- THEN the command saves its state and ends, and `agents-bunker run` ends after it

Verify: `cargo nextest run --test acceptance -E 'test(=jail::stop_signal_reaches_the_command)'`

### `jail:run-inside-the-jail-runs-as-is` — Run inside the jail runs the command as it is

While a process is inside the jail, `agents-bunker run` MUST run its command in that same jail, with the arguments and the variables of its agent file.

#### Scenario: An agent starts another agent

- GIVEN an agent runs in the jail
- WHEN it runs `agents-bunker run -- <other agent>`
- THEN the other agent starts with the same view, and its exit status comes back

Verify: `cargo nextest run --test acceptance -E 'test(=jail::run_inside_the_jail_runs_as_is)'`

### `jail:two-marks-prove-the-jail` — Two marks prove the jail

The program MUST count itself as inside the jail only when the variable `AGENTS_BUNKER_JAIL` is `1` and the folder `/run/agents-bunker` exists.

#### Scenario: A forged variable

- GIVEN the host, where `/run/agents-bunker` does not exist
- WHEN the user runs `AGENTS_BUNKER_JAIL=1 agents-bunker run -- true`
- THEN the exit code is 70, and the command does not run

Verify: `cargo nextest run --test acceptance -E 'test(=jail::two_marks_prove_the_jail)'`

### `jail:layout-has-safe-defaults` — The default layout is safe

The default layout MUST show each path of the [interface contract](./SPEC-jail/interface-contract.md#default-layout) with the access that it states, and give the jail an empty private `/tmp`, `/run`, runtime folder, and home folder. A path of that contract inside one of these folders is still there. A command in the jail gains no new privileges, for example from a program with the setuid bit. Each other file of `$XDG_CONFIG_HOME/git` is absent, unless a list names it or the folder is behind a link to a place that the session sees, and `tokens:secret-file-is-hidden-in-the-jail` hides its `credentials`. The user documentation says that git ignores a missing included file with no message, and can then use another user name, so that a commit gets a wrong author. So a user with such an absent file names it under `jail.read_only`, and also its target where the file is a link. It also says that a session can show the old or the new content of a git file that a program of the host replaces, until its next start, and that a change inside `hooks` can show at once.

#### Scenario: Two sessions and a temporary file

- GIVEN a session wrote `/tmp/a`, the caller has `NoNewPrivs` 0, and `~/.config/git` holds `config`, `credentials`, and `work.inc`
- WHEN a second session lists `/tmp`
- THEN it does not see `a`, it cannot write to `/usr` or `/etc`, it sees only `config` in `~/.config/git`, `agents-bunker config list` and `git config user.name` give the values of the host, and `/proc/self/status` holds `NoNewPrivs` with the value 1

Verify: `cargo nextest run --test acceptance -E 'test(=jail::layout_has_safe_defaults) | test(=jail::command_gains_no_new_privileges)'`

### `jail:user-extends-the-layout` — The configuration extends the layout

Where the configuration lists a path under `jail.read_only`, `jail.writable`, or `jail.hidden`, the jail MUST show it read-only, show it writable, or hide it.

A path under `jail.hidden` stays hidden when another list holds it or its parent. A hidden file that a program of the host replaces during the session can appear in the jail. The user documentation states this risk, and advises to hide a folder in place of a file.

#### Scenario: A hidden folder in an open parent

- GIVEN `jail.read_only` holds `~/.config/tool` and `jail.hidden` holds `~/.config/tool/secrets`
- WHEN a command lists `~/.config/tool`
- THEN the folder is readable, and `secrets` shows no content

Verify: `cargo nextest run --test acceptance -E 'test(=jail::user_extends_the_layout)'`

### `jail:missing-path-is-handled-by-its-kind` — A missing path is handled by its kind

If a configured path does not exist, then the program MUST skip a read-only path, and stop the start with exit code 70 for a writable one and name it.

This also holds for the paths of the agent file that `run` picks. Where a variable is set and names no existing folder, the start stops with 70 for a read-only path too. Where a path of `jail.hidden` does not exist, the session starts, and stderr names the path and says that nothing is hidden there.

#### Scenario: A cache folder that nobody created

- GIVEN `jail.writable` holds `~/.cache/foo`, which does not exist
- WHEN the user starts a session
- THEN the exit code is 70, and stderr names `~/.cache/foo` and `agents-bunker setup`

Verify: `cargo nextest run --test acceptance -E 'test(=jail::missing_path_is_handled_by_its_kind)'`

### `jail:links-stay-links` — A symbolic link stays a link

Where a listed read-only path is a symbolic link, the jail MUST show the same link with the same target. Where a writable path, or a folder that a variable names, is a link in a place that the session cannot write, a command reaches the place behind the link at that path, with the access of the list. In each other place, `jail:read-only-inside-writable` holds. Where `/etc/resolv.conf` is a link into `/run`, the jail also shows its target read-only, so that names resolve. Outside the jail, the program follows no link in a place that a session can write, where it writes, creates, or removes something, and where it reads what decides the project of a session, its variables, or what the jail shows. The session that starts or runs there counts, and the limits of `jail:read-only-inside-writable` and of `write-set:session-writes-its-repository` stay. This holds at the moment of the action, because a session can run at the same time. A link in a place that no session can write, such as a projects folder that leads to another disk, works as before, except in the name of a table `projects."<folder>"`, by `config:context-comes-from-the-folder`. The program replaces a link only in the place of a client file, by `services:session-gets-only-enabled-services`. In each other case, also for a link on the way, the action for that place does not happen, and a message that the program prints anyway names the place in one line. The start stops only where another rule says so.

#### Scenario: A generated file in the home folder

- GIVEN `~/.gitconfig` is a link into a store that the jail shows, and `jail.writable` holds `~/.cache/foo`, which is a link to a folder that no list names
- WHEN a command runs `readlink ~/.gitconfig`, and then writes a file into `~/.cache/foo`
- THEN the first prints the target of the host, and the file is in the folder behind the second link

Verify: `cargo nextest run --test acceptance -E 'test(=jail::links_stay_links)'`

### `jail:read-only-inside-writable` — A folder can be read-only inside a writable one

Where the configuration lists a folder under `jail.protected`, the jail MUST show it read-only inside its writable parent, and create it when it is missing.

Where a path that the configuration or a catalog file names is inside a writable folder of the host, and it is read-only, masked, or hidden, no command in the jail can rename or remove a folder that leads to it from that writable folder. The same holds for a configuration or catalog file, and for a folder of `jail.projects` in a place of the host that the session can write. Such a place is also a worktree of its repository, an entry beside its main checkout that a pattern opens, and a kept part of a masked folder. A new entry can then never take the place of the path. A rename out of such a folder or into it fails, as between two file systems. Where a projects folder stands inside a checkout or a worktree, `git worktree remove` of that worktree fails, and so does a `git checkout` that removes a folder above the projects folder. The user documentation says so. In the private home folder, such a rename changes nothing on the host and can pass.

The rule covers the commands of this session. Where another session shows the same writable folder without this protection, or a program of the host moves such a folder, a hidden file can show at its new place, and a new entry can take the old one. The same limit holds for each rule of another spec that hides a path or shows it read-only. The user documentation states this limit. It advises to end the open sessions after a change that closes a path, and to move no folder that holds a secret while a session runs. Where a git path of the default layout, or a configuration or catalog file, is a link into a folder that the session can write, and a program of the host replaces the file behind it, such as `git config`, a command can possibly write the new file. The host or the next session then trusts it. The user documentation states this risk, and advises to change such a file only while no session can write its folder.

Where a configuration or catalog file, a git path of the default layout, which is `~/.gitconfig`, the git folder, or an entry of the default layout in it, also in a real folder among them, or a masked or hidden path is reached through links, this rule covers each link on the way and the place at the end. The jail hides that place for a masked or hidden path, and shows it read-only for each other one. Where `~/.gitconfig` or the git folder is missing at a place of the host that the session can write, with a link at any step of the way or not, the start stops with exit code 78. The same holds for an entry of the default layout in the git folder that is a link to nothing at such a place. The private home folder of a session is no such place. The message names the missing path, says whether to create an empty file or an empty folder, and says that a session with that place closed starts too. The program creates none of them itself. The user documentation says that `git config --global` writes into `~/.gitconfig` once that file exists. Where a part of such a path inside the writable folder is a symbolic link, the start stops with exit code 78 and names the path, because a command can point the link to another place. The same holds for a path that is writable itself, and for the path of a projects folder as `jail.projects` writes it, also where only one of several links on that path stands in such a place, or beside the main checkout of the session. A link that no such path goes through stops nothing, also where it leads to a projects folder. For a writable path and a projects folder, the message names the link, its real place, and the line to change, and says to make sure first that the link leads to the right place. Otherwise a later session can read private files behind a changed link, or get the variables of another project. The user documentation says that both can still happen in two cases: a session already runs when the user adds the link, or a session changed the link before that.

The patterns of `jail.write_projects`, and the files that `write-set:git-hooks-stay-protected` and `write-set:protected-files-join-the-guard` protect, follow `SPEC-write-set.md` in place of this rule. A path that `jail.read_only` names too follows this rule.

#### Scenario: A run folder inside a state folder

- GIVEN `~/.local/state/foo` is writable and `~/.local/state/foo/run` is protected and missing
- WHEN a session starts, and a command writes to both
- THEN the write to the parent passes, and the write to `run` fails

#### Scenario: A git file behind a link

- GIVEN `~/.gitconfig` is a link to `~/Projects/dotfiles/gitconfig`, and a session starts in `~/Projects/dotfiles`
- WHEN a command writes to that file, and then renames it
- THEN both fail, and `git config user.name` gives the value of the host

#### Scenario: A link above a missing git folder

- GIVEN `~/.config` is a link to `~/Projects/dotfiles/config`, which holds no `git`, and a session starts in `~/Projects/dotfiles`
- WHEN the user runs `agents-bunker run -- true`, creates an empty `~/.config/git` on the host, and runs it again
- THEN the first exit code is 78, and stderr names `~/.config/git` and an empty folder, and the second one is 0

#### Scenario: A host with no git settings

- GIVEN the host has no `~/.gitconfig` and no `~/.config/git`
- WHEN the user runs `agents-bunker run -- true`, and then again with the home folder under `jail.writable`
- THEN the first exit code is 0, the second one is 78, and the host still has no git file and no git folder there

#### Scenario: A renamed parent folder

- GIVEN `~/.local/state/foo` is writable, and `~/.local/state/foo/a/run` is protected
- WHEN a command renames `~/.local/state/foo/a`, and then writes to `~/.local/state/foo/a/run`
- THEN the rename fails, and the write fails

#### Scenario: A listed path that is a link

- GIVEN `~/.local/state/foo` is writable, a list names `~/.local/state/foo/run` as protected, read-only, masked, or hidden, and an agent replaced it with a symbolic link to `~/private`
- WHEN the user runs `agents-bunker run -- true`
- THEN the exit code is 78, and stderr names `~/.local/state/foo/run`

#### Scenario: A hidden login that is a link

- GIVEN a list hides `~/.foo/login`, which is a link to `~/Projects/dotfiles/foo/login`, and the session cannot write in `~/Projects/dotfiles`
- WHEN a command reads `~/Projects/dotfiles/foo/login`
- THEN the read fails

Verify: `cargo nextest run --test acceptance -E 'test(=jail::read_only_inside_writable)'`

### `jail:variables-can-name-folders` — A variable can name a folder

Where a list names an environment variable in place of a path, the jail MUST use the folder that the variable holds when the session starts. Where it is unset or empty, an `XDG` variable of [the configuration contract](./SPEC-config/interface-contract.md#configuration-keys) has its default, and each other variable adds nothing. Where the value is a relative path or holds a `..` part, the start stops with exit code 78 and names the variable, also when the folder does not exist. Where a missing folder stops the start by `jail:missing-path-is-handled-by-its-kind`, the message names the variable and its value. No message prints the value of a variable that no list names. In a list of writable paths, only the value in the environment of the caller counts, and never one of `jail.env`, of `projects."<folder>".env`, or of a file that a session can write. The user documentation advises to write a full path there, or a variable that the starting command itself sets, as a wrapper with login groups does. A variable that a loader can take from a project does not belong there, because such a loader does not always ask again when a file of the project changes. Such a value can then also change which programs start on the host, and this limit exists without the program.

#### Scenario: A caller picks the state folder

- GIVEN an agent file lists `$CODEX_HOME` as writable, and the caller sets it to `/srv/state/7`
- WHEN the session starts
- THEN the jail shows `/srv/state/7` writable

#### Scenario: A value that climbs out of its folder

- GIVEN `jail.writable` holds `$TOOL_DIR`, and the caller sets it to `/srv/state/../private`
- WHEN the session starts
- THEN the exit code is 78, and stderr names `TOOL_DIR`

Verify: `cargo nextest run --test acceptance -E 'test(=jail::variables_can_name_folders)'`

### `jail:masked-folder-keeps-named-parts` — A masked folder keeps only its named parts

Where an entry masks a folder, the jail MUST show an empty private folder that holds only the subfolders that the entry keeps, the paths inside it that an entry of `read_only` or `writable` names, and each client file that the jail shows there.

Where the masked folder does not exist and its parent is visible in the jail, the program creates it on the host with mode 0700 before the start, so that it stays hidden when the host fills it later. Both sentences hold inside a read-only folder and inside a writable one. The program also creates each missing subfolder that the entry keeps, so that its files stay after the session. A kept part can be a link on the host. It then counts as a writable path in `jail:links-stay-links`, `jail:read-only-inside-writable`, and `jail:missing-path-is-handled-by-its-kind`, so the program creates no target of a link to nothing. A protected or a hidden path wins, also behind the link. The state folder and the data folder of agents-bunker count as masked folders that the configuration names, also for `jail:read-only-inside-writable`. The program creates both before the start, by `saves:saves-are-open-and-tokens-are-closed` and `agents:sessions-have-a-folder-of-their-own`.

#### Scenario: A state folder with a login file

- GIVEN a folder holds `login.json`, `history/`, and `old`, which is a link to a folder that no list names, and its entry masks it and keeps `history` and `old`
- WHEN a command lists the folder, and then writes a file into `history` and one into `old`
- THEN it sees only `history` and `old`, and both files are on the host, the second one in the folder behind the link

#### Scenario: A settings file inside a masked folder

- GIVEN a folder holds `login.json` and `settings.json`, its entry masks it, and `read_only` names `settings.json`
- WHEN a command reads both files and writes to the second
- THEN only the read of `settings.json` passes

Verify: `cargo nextest run --test acceptance -E 'test(=jail::masked_folder_keeps_named_parts)'`

### `jail:host-sockets-are-closed` — The sockets of the desktop and the key agents are closed

The jail MUST remove each variable that names a socket of ssh-agent, gpg-agent, D-Bus, X11, or Wayland, and show none of those socket files. Where the kernel can scope abstract sockets, which is from Linux 6.12, the jail also closes each abstract socket that a process outside made, such as one of an X server. The user documentation names four limits. Where such a variable names a link to nothing in a folder that the session sees, a socket that comes to that place later is open to the session. A command can then use the keys of an SSH agent there. An older kernel leaves the way of the abstract sockets open. A service that is reached only over such a socket does not work in a session. A `bwrap` with the setuid bit is not proven.

No command in the jail can use the key store of the Linux kernel. The jail refuses the system calls `add_key`, `request_key`, and `keyctl` in each form that the processor has, such as the 32-bit form and the x32 form on x86_64. A refused call fails with `Function not implemented`, and the process goes on. A program in a form that the jail does not know does not run. The user documentation says that a tool that keeps its keys there does not work in a session, such as `keyctl` and Kerberos with a ticket cache of the type `KEYRING`. It also names each form of a processor on which no test of this refusal ran. Where the jail cannot set up this refusal, the session does not start, by `jail:failed-start-runs-nothing`.

#### Scenario: A loaded ssh key

- GIVEN on an x86_64 host, `ssh-add -l` lists a key, and the session keyring of the caller holds another one
- WHEN a command in the jail runs `ssh-add -l`, and then reads the other key by its number, once with the 64-bit form of `keyctl` and once with the 32-bit form
- THEN the first cannot reach an agent, both reads fail with `Function not implemented`, and the process goes on

Verify: `cargo nextest run --test acceptance -E 'test(=jail::host_sockets_are_closed)'`

### `jail:network-and-processes-are-shared` — The network and the process table are those of the host

The jail MUST share the network and the process table of the host, and keep its shared memory private. A process that a command leaves behind can go on after the session, and the user documentation states this limit. Each jail has a user namespace of its own, also where `bwrap` has the setuid bit. So a session can open neither the environment, the memory, the root folder, the current folder, nor an open file of a process outside its own jail. The start commands of these processes stay visible. The user documentation says so, and advises to put no secret into a command line.

#### Scenario: A server and two processes outside the jail

- GIVEN a server of the user listens on `127.0.0.1:9000`, and the test started one process on the host and one in a second jail
- WHEN a command in the jail opens that address, starts a process of its own, and reads the link `/proc/<pid>/ns/user` of all three processes
- THEN the address answers, the first two reads fail with `Permission denied`, and the third one passes

Verify: `cargo nextest run --test acceptance -E 'test(=jail::network_and_processes_are_shared)'`

### `jail:jail-ends-with-its-parent` — The jail ends with its parent

When the process that started the jail ends, the jail MUST end the command. After a signal of `jail:stop-signal-reaches-the-command`, the command keeps its 5 seconds, also when that process ended.

#### Scenario: A killed parent

- GIVEN a session runs with no terminal
- WHEN the parent process is killed
- THEN no process of the command that the jail started directly is left

Verify: `cargo nextest run --test acceptance -E 'test(=jail::jail_ends_with_its_parent)'`

### `jail:configuration-sets-variables` — The configuration sets variables in the jail

Where the configuration, a tool file, or a service file in use sets a variable, the jail MUST give it to the command. Where two of them set the same variable, the configuration of the user wins. If two catalog files set it to different values, the program rejects the configuration and names both. An agent file and the one that it extends count as one file. A variable of `projects."<folder>".env` reaches each session of that project, its linked worktrees included, and no session of another project. The project of a session is the `context.project` of `agents-bunker config list --json`, so a linked worktree of a repository with a separate git folder is a project of its own. A place that only one side names never counts, by `config:context-comes-from-the-folder`.

#### Scenario: A project value

- GIVEN `projects."~/Projects/foo".env` sets `TEST_SERVER`
- WHEN a session starts in that folder, one in its linked worktree `~/Projects/foo@fix`, and one in `~/Projects/bar`
- THEN only the first two have the variable

Verify: `cargo nextest run --test acceptance -E 'test(=jail::configuration_sets_variables)'`

### `jail:variables-of-the-caller-pass` — The variables of the caller pass

When a session starts, the jail MUST give the command each variable of the caller, except those of `jail:host-sockets-are-closed`, `agents:token-variable-is-handed-over`, and `jail.remove_env`. For a variable under `session.folders` of an agent file, `agents:sessions-have-a-folder-of-their-own` holds. Where the caller and the configuration or a catalog file set the same variable, the caller loses. A secret that the shell of the user holds, and that the user did not list, reaches the agent. The user documentation says so.

#### Scenario: A session manager passes a value

- GIVEN a caller sets `SESSION_NAME`, and `jail.remove_env` holds `MY_KEY`, which is also set
- WHEN the caller runs `agents-bunker run -- env`
- THEN the output holds `SESSION_NAME` and not `MY_KEY`

Verify: `cargo nextest run --test acceptance -E 'test(=jail::variables_of_the_caller_pass)'`
