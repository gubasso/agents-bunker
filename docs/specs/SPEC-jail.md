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

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=jail::unlisted_path_is_absent) | test(=doctor::layout_that_does_not_hold_is_named) | test(=jail::open_files_of_the_caller_stay_outside)'`

### `jail:run-returns-the-status-of-the-command` — Run returns the status of the command

When the command in the jail ends, `agents-bunker run` MUST exit with the status of that command. It exits with 127 when the command does not exist, with 126 when it is not executable, and with 128 plus the number of the signal when a signal ended the command. The command starts in the folder of its caller.

#### Scenario: A failing test suite

- GIVEN a command that exits with 3
- WHEN the user runs `agents-bunker run -- <command>`
- THEN the exit code is 3

Verify: `cargo nextest run --test acceptance -E 'test(=jail::run_returns_the_status_of_the_command)'`

### `jail:failed-start-runs-nothing` — A failed start runs nothing

If the jail cannot start, then `agents-bunker run` MUST exit with 70, name the cause, and leave the command unstarted. The arguments of the command count for the limit of `bwrap` too. With too many of them, which is about 9000 where little else counts, the start stops in this way, and the message of `bwrap` names the cause. The user documentation states this limit. Where a program that the jail needs is missing or too old, stderr names that program and the oldest version that works. For `bwrap`, this is 0.12.0, also for the check `jail-starts`. The user documentation says that a distribution can carry the repair for CVE-2026-87766 under an older number, and that the program refuses that package too. Where a `bwrap` with the setuid bit does not start, stderr names that bit as a possible cause. The start also stops where `HOME` is unset or names no folder, or where a folder of `jail.projects` does not exist, and stderr names it. A relative path in `HOME` counts as no folder, also where a list names `HOME`.

#### Scenario: User namespaces are off

- GIVEN the kernel refuses user namespaces
- WHEN the user runs `agents-bunker run -- touch ran` in a project
- THEN the exit code is 70, stderr names user namespaces, and the project holds no file `ran`

#### Scenario: A part of the host is old or missing

- GIVEN the `bwrap` of the host reports version 0.11.2, `HOME` names no folder, a folder of `jail.projects` does not exist, or the kernel is too old to scope signals and no line sets `processes`
- WHEN the user runs `agents-bunker run -- touch ran` in a project
- THEN the exit code is 70, stderr names `bwrap` with the oldest version that works, `HOME`, that folder, or the kernel and `manage`, and the project holds no file `ran`

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=jail::failed_start_runs_nothing) | test(=jail::kernel_that_cannot_scope_signals_needs_manage) | test(=jail::start_with_a_missing_folder_runs_nothing)'`

### `jail:stop-signal-reaches-the-command` — A stop signal reaches the command

When `agents-bunker run` receives SIGTERM or SIGHUP, or its terminal closes, the program MUST pass the signal to the command, and end the command when it still runs 30 seconds later. A closed terminal counts as SIGHUP. The user documentation says that a session whose command ignores the signal can go on for these 30 seconds.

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

The default layout MUST show each path of the [interface contract](./SPEC-jail/interface-contract.md#default-layout) with the access that it states, and give the jail an empty private `/tmp`, `/run`, runtime folder, and home folder. A path of that contract inside one of these folders is still there. The user documentation says that the layout hides the stored dumps of programs from sessions only, and that they stay on the host for every other program of the user. It also says that a session cannot read the stored journal, for example to look into a failure of a service, and that the line `/var/log/journal/` under `jail.show` opens it for each session. So does one for a folder above, such as `/var/`, and on a host that keeps its journal in memory, the line is `/run/log/journal/`. It says that a session can then read there all that the user can read, such as what the programs of the user wrote, the variables of a program that crashed, and on some hosts the log of the whole host, and that a line for `/var/log/journal` counts only under `jail.show`, and not under `jail.write` alone, in an agent file, or in a tool file. A command in the jail gains no new privileges, for example from a program with the setuid bit. Each other file of `$XDG_CONFIG_HOME/git` is absent, unless a list names it or the folder is behind a link to a place that the session sees, and `tokens:secret-file-is-hidden-in-the-jail` hides its `credentials`. The user documentation says that git ignores a missing included file with no message, and can then use another user name, so that a commit gets a wrong author. So a user with such an absent file names it under `jail.show`, and also its target where the file is a link. It also says that a session can show the old or the new content of a git file that a program of the host replaces, until its next start, and that a change inside `hooks` can show at once.

#### Scenario: Two sessions and a temporary file

- GIVEN a session wrote `/tmp/a`, a server of the user listens on the socket `$XDG_RUNTIME_DIR/foo.sock`, the caller has `NoNewPrivs` 0, and `~/.config/git` holds `config`, `credentials`, and `work.inc`
- WHEN a second session lists `/tmp`, connects to that socket, counts the entries of `/var/lib/systemd/coredump`, `/var/crash`, and `/var/spool/abrt` with no name in its output, and runs `stat -L -c %d:%i` on these three and on `/var/log/journal`. A third one, with `/var/log/journal/` under `jail.show`, runs that `stat` on this folder. A fourth one, with `/var/` there, does each count and each `stat` of the second one
- THEN in the second and the fourth session, each count is 0 or the folder is missing, and `stat` prints for none of the three counted folders the line that it prints on the host. For `/var/log/journal`, the second one never prints the line of the host. The third and the fourth one print it where the host has the folder and no link is on the way to it. The second one does not see `a`, the connection fails, it cannot write to `/usr` or `/etc`, it sees only `config` in `~/.config/git`, `agents-bunker config list` and `git config user.name` give the values of the host, and `/proc/self/status` holds `NoNewPrivs` with the value 1

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=jail::layout_has_safe_defaults) | test(=jail::command_gains_no_new_privileges) | test(=jail::sockets_in_the_runtime_folder_are_closed)'`

### `jail:user-extends-the-layout` — The configuration extends the layout

Where a line of `jail.show` or `jail.write` opens a path, the jail MUST show the path, and let a command write it only where a line of `jail.write` opens it or the write set of the session holds it. Each agent file and each tool file has the same two lists. The lists have the syntax of gitignore, reversed: a line opens what it matches, and a line that starts with `!` closes it. The last matching line wins, also inside a folder that an earlier line opened, so the order of the lines counts. The [interface contract](./SPEC-jail/interface-contract.md#a-line-of-show-or-write) gives each form of a line. A `!` line of `show` hides a path, also in a folder that `write` opens, except a place that the sentence on closed folders opens. A `!` line of `write` keeps a path read-only, also in the write set of a session. What the program itself hides or protects, such as a secret file, wins over each line. The user documentation says that a line for a whole folder, such as `~/` or `~/.local/`, can open such a folder of the gateway or of another session where the caller has another value of its `XDG` variable, by `program:state-folder-is-closed`. Each file is read by itself, and a path is closed where one file closes it. In a folder that a catalog file closes, also under `hidden_folders`, a line of the configuration, or an own line of an agent file that extends this file, directly or through other files, opens only a place inside that it names with no wildcard, such as one hook script. An own line opens nothing that is closed below that place. In such a closed folder, one of `write` also opens nothing more where the extended file names a place below it under `show`, also a missing one. Where an own line of `write` opens a folder that is not closed, such as `~/.agents/` with `codex`, the user documentation says that a session can create a missing place of that kind there. In a folder that a catalog file closes, a line of a catalog file that does not extend this file opens no place for reading that this file keeps closed, and none for writing that this file does not open for writing.

The lines match what exists when the session starts. A hidden folder also hides each file that comes later. In each other folder, a new path that matches a `!` line is readable until the next session, and so is a hidden file that a program of the host replaces. The search for the matches runs only once, so another session that moves a folder in the same writable place during this time can keep a file from it. The user documentation states these risks, and advises to hide a folder, and never a link to one, in place of a file. It also says that a second hard link of a hidden file at another visible path still shows the content, and names two ways out: a `!` line for that path too, or no hard link to a secret. It says that a single file that a line of `show` names can stay in its old state in each open session, after a program of the host replaces it with a rename, until that session ends. A hidden folder is a private folder that holds only what a later line opens and each client file that the jail shows there. A hidden file in an open folder is an empty file, so no command can read its content, change it, or remove it. The empty file is in the state folder of agents-bunker. The user documentation says that the removal of a folder with a hidden file fails, and that a later line, such as `testdata/`, shows the files of one folder again. It says that git sees a hidden file that it tracks as changed, and the files of a hidden folder as deleted. A session can commit that, a later merge brings it to the host, and the content stays readable in the history of the repository. The ways out are to take such files out of git first, or to show them with a later line. It also says that a move into another writable folder copies the folder, with an empty file in place of a hidden one. No file is lost, because its content is still at the old place.

Where a line of `jail.show` or of a catalog file under `show` names, with no wildcard, a place that the session can otherwise write, and no line of `write` in the same file matches that place itself, the place is read-only with no message. This holds also where another file opens the place for writing. The user documentation says that a line of `jail.write` for a place that a catalog file shows this way changes nothing, and that an own copy of that file opens it. A line that takes back an earlier `!` line of `jail.show` changes nothing for writing. Where the hidden files, the paths that stay read-only in the write set or beside a main checkout, the other entries in an open folder of a secret file, and the variables of the session are together more than `bwrap` can take, the start stops with exit code 78. The message says that this is too much. It names the number of files and folders that the session hides or protects, and the number of variables. It also names the folder that directly holds the most of the files and folders that the session hides in any folder, or keeps read-only beside a main checkout or by a `!` line of `write`, with their number there. The paths that the program protects in a git folder or in a project do not count for it. The message names four ways out: to hide a folder in place of its files, a narrower line of `write`, fewer variables, and to delete or move what does not belong in that folder. Where there is no such file or folder, it leaves out that folder and the fourth way.

#### Scenario: A hidden part, a pattern, and a way back

- GIVEN `jail.show` is `["~/.config/tool/", "!~/.config/tool/secrets/", "!*.key", "testdata/"]`, and the folder holds `a.key`, `b.toml`, `secrets/c`, and `testdata/d.key`
- WHEN a command reads all four
- THEN the session starts, and only the reads of `b.toml` and `testdata/d.key` give the content of the file

#### Scenario: A writable folder with closed files

- GIVEN `jail.write` is `["~/work/", "!~/work/run.sh"]`, `jail.show` is `["!*.key"]`, and `~/work` holds `run.sh`, `old/a.key`, `b/b.key`, `c/c.key`, and a folder `.git`
- WHEN a command writes to `run.sh`, renames it, reads `old/a.key`, moves `old` into `.git` and reads the file there, removes that folder, writes `new.key`, and takes away the right to list `b` and the right to enter `c`. A command in the next session tries to give both rights back, and reads all four files
- THEN only the move, the write of `new.key`, and the changes of the rights pass in the first session, no read of a `.key` file shows its content, stderr of the next session names one of `b` and `c` and the number 2, and the host still has all four files

#### Scenario: A hidden file that git tracks, and more files than fit

- GIVEN `jail.show` is `["~/data/", "!*.key", "!.env"]`, `~/data` holds 5000 files that end in `.key`, and git tracks `.env` in `~/Projects/foo`. `~/Projects/a.ws` holds the repository `a` and 5000 empty files
- WHEN a session starts in `foo`, and then again with `!~/data/` as the last line, and a command runs `git status`. A third session starts like the second one, but the caller sets 3100 more variables. A fourth one starts like the second one, but in `~/Projects/a.ws/a`
- THEN the first exit code is 78, and stderr names the number and says to hide a folder in place of its files. The second session starts, the output names `.env` as changed, and the file on the host has its content. The third exit code is 78, and stderr names the number of variables. The fourth one is 78 too, and stderr names `~/Projects/a.ws` with the number there and says to delete or move what does not belong there

#### Scenario: Two closed paths in one folder

- GIVEN `jail.write` is `["~/work/"]`, `jail.show` is `["!*.key"]`, and `~/work/sub` holds `a.key`. In the first session, nothing else in `sub` is closed, and in the second one, `!*.pem` also hides `b.pem` there. In each of the next four, one more path in `sub` is closed: the folder `p` by `jail.protected`, the file `z` or the file `a` by its path in a `!` line of `jail.show`, or the file `x/y/run.sh` by one of `jail.write`. The seventh one starts in the project `~/Projects/foo` with the repository `lib` in it, which holds the file `private`, `~/Projects/foo/lib/` in `jail.write`, and `!~/Projects/foo/lib/private` in `jail.show`. The last one has `["~/.local"]` as `jail.write` and `["!agents-bunker"]` as `jail.show`, and a stored token and a login of the sessions exist
- WHEN a command in each of the first six reads `sub/a.key`, writes to it, creates `sub/new`, and then renames `sub`. In the seventh one, a command writes to `lib/.git/config` and to a new file in `lib/.git/hooks`, and in the last one, a plain command reads the token and the login and writes to both
- THEN no read shows the content of `a.key`, each write to it fails, the new file is on the host, and only the first two renames pass, so it then stands in the renamed folder. Both writes in `lib/.git` fail, and each read of the token and the login fails. On the host, `a.key`, `lib/.git/config`, the token, and the login are unchanged, and `hooks` has no new file

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=jail::user_extends_the_layout) | test(=jail::closed_files_stay_closed_in_a_writable_folder) | test(=jail::hidden_part_and_a_pattern_have_a_way_back) | test(=jail::tracked_file_can_be_hidden_and_too_many_files_cannot) | test(=jail::closed_path_stays_closed_beside_another_one)'`

### `jail:missing-path-is-handled-by-its-kind` — A missing path is handled by its kind

If a configured path does not exist, then the program MUST skip a path of `show` and a login file of the host that an agent file names under `login.files`, in use or not, and stop the start with exit code 70 for each other path of `jail.write` and name it. The message says whether a file or a folder is missing, and names `agents-bunker setup`, which creates it. A line that ends in `/` names a folder, and each other one a file. Where a variable is set and names no existing folder, and where a path of `write` is a link to nothing, the start stops with 70 too, for each list of the configuration and of a catalog file. The same holds for a link to nothing above a missing path that `write` of a catalog file names: the message names the link and the missing place, and the program does not create the target of the link. Where the session can change that link, it stops with 78 by `jail:read-only-inside-writable`. A line with a wildcard that matches nothing stops nothing, except for a link on the way to a secret, or to the data folder or the state folder of the program, by `jail:read-only-inside-writable`. A line of `jail.write` inside `jail.projects` that matches nothing stops nothing either. The same holds for a path of `write` of a catalog file that goes through a link below a projects folder, also where the link leads to nothing, by `jail:links-stay-links`, except where `jail:read-only-inside-writable` stops the start with 78. Before the start, the program creates each other missing path that `write` of a catalog file names with no wildcard, except a login file, by `agents:needed-login-is-an-accepted-risk`. It creates a missing folder that a `!` line of its `show` names only where the session sees a folder of the host above it, or above the real place to which its path leads. A folder has the mode 0700. So the state of a program stays for the next session, and a login that the host creates later stays hidden. Where a `!` line of the configuration with no wildcard names a missing path, the session starts, and stderr names the path and says that nothing is closed there. The user documentation says to create such a folder first, because the program does not create it, and a later one can show until the next session.

#### Scenario: A cache folder that nobody created, and a link to nothing

- GIVEN `jail.write` holds `~/.cache/foo/`, which does not exist. A tool file names `~/.tool/tasks/` under `write`, and `~/.tool` is a link to the missing folder `/mnt/disk/tool`
- WHEN the user starts a session with that tool file not in use, starts one with it in use and `jail.write` empty, creates `/mnt/disk/tool`, and starts that one again
- THEN the first exit code is 70, and stderr names `~/.cache/foo`, a folder, and `agents-bunker setup`. The second one is 70, stderr names `~/.tool` and `/mnt/disk/tool`, and `/mnt/disk/tool` still does not exist. The third session starts, and `/mnt/disk/tool/tasks` exists on the host

#### Scenario: A state folder with parts that stay

- GIVEN `~/.tool` holds `cache.json`, `settings.json`, `keys/a.key`, and `old`, which is a link to a folder that no list names. A tool file in use hides `~/.tool/`, shows `settings.json`, `history/`, and `old/` in it, and opens the last two under `write`
- WHEN a command lists `~/.tool` and writes to each of the three, once with `jail.show` empty, once with `~/` in it, and once with `["~/.tool/cache.json", "~/.tool/keys/", "!*.key"]`
- THEN the first two sessions see only these three, the write to `settings.json` fails, and the other two files are on the host, the second one in the folder behind the link. The third session also sees `cache.json` and `keys`, and no read of `keys/a.key` shows its content

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=jail::missing_path_is_handled_by_its_kind) | test(=jail::missing_path_behind_a_link_is_created_at_its_real_place) | test(=jail::state_folder_keeps_only_its_listed_parts) | test(=jail::part_of_a_hidden_folder_can_be_a_link)'`

### `jail:links-stay-links` — A symbolic link stays a link

Where a path of `show` is a symbolic link, the jail MUST show the same link with the same target. Where a path of `write`, or a folder that a variable names, is a link in a place that the session cannot write, a command reaches the place behind the link at that path, with the access of the list. In each other place, `jail:read-only-inside-writable` holds. Where `/etc/resolv.conf` is a link into `/run`, the jail also shows its target read-only, so that names resolve. A line with a wildcard follows no link. So where a `!` line with a wildcard matches a link, the link stays, and a command can read the place behind it where the session sees that place. The user documentation states this limit. A `!` line with no wildcard also closes the place at the end of the link. A line of `show` or `write` that opens, of the configuration or of a catalog file, opens nothing behind a link below a folder of `jail.projects`, and the program creates nothing there for it, also where no session can change the link. Such a line of `show` still keeps the place there read-only where the session can otherwise write it, by `jail:user-extends-the-layout`. The user documentation names the way out, which is a line with the real place. For each such line with no wildcard, a start that no rule stops prints one line on stderr and goes on. It names the path, the link, and the real place, and says to name the real place in a line, if it is the place that the user means, because a session can change a link. It prints nothing where the session has the real place in another way, with the access of that line. All this holds, as for a line of `write`, also for each login file of the host that an agent file shows. The way out there is the real place in that field. Otherwise work can get lost with no message: where the state folder of an agent leads into a repository in the projects, and a part of it there is a second link, what the agent writes there is not kept. Where the path of a client file of `session_files` or `session.files` goes through a link below a folder of `jail.projects`, the program creates nothing at the real place on the host, and the entry lets no session read or change a file of the host there. Where an agent file in use has a path as a key of `session.folders`, and this path goes through such a link, or the path or its real place is a folder of `jail.projects` or below one, the start stops with exit code 78 before anything there is created, read, or changed. The message names the agent file, the path, the link where there is one, and the real place, and says to use a real folder outside the projects folders. Otherwise a session can move the place that such a path names, or commit the login there. The same stop comes for each session where the data folder or the state folder of agents-bunker, or its real place, is a folder of `jail.projects` or below one, and not at its default place, which is `~/.local/share` or `~/.local/state`. The default place stops nothing for this reason, also where it is a link into a projects folder, and where the variable names it. The message names the variable, its value, the real place where it differs, and two ways out: to set it to a folder outside the projects folders, or to unset it for this command. The user documentation states this stop. A command that starts no session goes on, except `agents-bunker setup`, by `setup:setup-makes-a-host-ready`. Outside the jail, the program follows no link in a place that a session can write, where it writes, creates, or removes something, and where it reads what decides the project of a session, its variables, or what the jail shows. The session that starts or runs there counts, and the limits of `jail:read-only-inside-writable` and of `write-set:session-writes-its-repository` stay. This holds at the moment of the action, because a session can run at the same time. A link in a place that no session can write, such as a projects folder that leads to another disk, works as before, except in the name of a table `projects."<folder>"`, by `config:context-comes-from-the-folder`. The program replaces a link only in the place of a client file, by `services:session-gets-only-enabled-services`. In each other case, also for a link on the way, the action for that place does not happen, and a message that the program prints anyway names the place in one line. The start stops only where a rule says so.

#### Scenario: A generated file in the home folder

- GIVEN `~/.gitconfig` and `~/.config/tool/a.toml` are links into a read-only store that the jail shows, `jail.show` holds `~/.config/tool/a.toml` and `~/Projects/bar/deploy/config`, `deploy` is a link to `~/private`, and `jail.write` holds `~/.cache/foo/`, which is a link to a folder that no list names
- WHEN a session starts in `~/Projects/foo`, and a command runs `readlink ~/.gitconfig`, reads `~/.config/tool/a.toml`, writes a file into `~/.cache/foo`, and reads `~/Projects/bar/deploy/config`
- THEN the session starts, the first prints the target of the host, the first read gives the content of the store, the file is in the folder behind the link, and the last read fails. stderr of the start names `~/Projects/bar/deploy/config`, `~/Projects/bar/deploy`, and `~/private/config`. With `~/private/config` in `jail.show` too, a later session reads that file, and stderr of its start names none of the three

#### Scenario: A login and a client file behind a link in a project

- GIVEN `~/Projects/a/deploy` is a link to `~/private`, which holds only `login`. An agent file shows the login file `~/Projects/a/deploy/login`, and has an entry of `session_files` for `~/Projects/a/deploy/client.toml`. A second agent file has the key `~/Projects/a/deploy/data` under `session.folders`, a third one the key `~/.foo`, which is a link to the folder `~/Projects/c/foo`, and a fourth one the key `~/Projects/c/bar`
- WHEN the user starts that agent in `~/Projects/b`, and a command reads and writes `login` and `client.toml` below `~/Projects/a/deploy`. Then the user starts the other three agents there
- THEN the first session starts, no read gives the content of `login` of the host, `~/private` on the host is unchanged and holds no `client.toml` and no `data`, and stderr of the first start names the path of the login file, the link, and the real place. Each other exit code is 78, and stderr names the agent file, the key, the real place, and for the second and the third one the link

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=jail::links_stay_links) | test(=services::client_file_in_a_folder_of_the_sessions_stays_or_comes_new) | test(=jail::folder_of_the_sessions_has_no_place_in_a_project) | test(=jail::login_and_client_file_behind_a_link_open_nothing) | test(=jail::line_that_opens_nothing_behind_a_link_is_named) | test(=jail::line_of_show_opens_nothing_behind_a_link_in_the_projects) | test(=jail::link_that_no_session_can_change_opens_its_place)'`

### `jail:read-only-inside-writable` — A folder can be read-only inside a writable one

Where the configuration lists a folder under `jail.protected`, the jail MUST show it read-only inside its writable parent, and create it when it is missing. With one exception, no command can write in it. This holds also where the session starts there, where a line of the configuration or an entry of a catalog file opens a place in it, and for each part of the write set, such as a git folder, a worktree, or a new entry beside the main checkout. The session starts all the same. The exception is a place of agents-bunker itself below the listed folder, which stays writable: each folder of the sessions of an agent or a service, also at a path that an agent file names. Where `jail.protected` names such a place or a folder in it, what it names is read-only. `jail.protected` shows no hidden place: a protected folder that is hidden, or that is in a hidden folder, stays hidden, and so does a hidden place in it. The user documentation names the exception, and says that the way out is to take the folder out of `jail.protected`, or to name a narrower one.

Where a path that the configuration or a catalog file names is inside a writable folder of the host, and it is read-only or hidden, no command in the jail can rename or remove a folder that leads to it from that writable folder. The same holds for a configuration or catalog file, and for a folder of `jail.projects` in a place of the host that the session can write. Such a place is also a worktree of its repository, and an entry beside its main checkout that a line of `write` opens. A new entry can then never take the place of the path. A rename out of such a folder or into it fails, as between two file systems. Where a projects folder stands inside a checkout or a worktree, `git worktree remove` of that worktree fails, and so does a `git checkout` that removes a folder above the projects folder. The user documentation says so. In the private home folder, such a rename changes nothing on the host and can pass. A rename also passes where nothing but `!` lines of `show` with no inner slash speaks against it, each of these lines acts in the whole writable folder, and no line of either list shows a path again that one of them hides. This session keeps the path hidden after the rename, and the next one with the same lists finds it at its new place. Where a line leaves the path visible and read-only, such as a `!` line of `write`, the rename fails. Otherwise a session can put a file of its own at the old place, and the host can then trust it. The rule covers the commands of this session. Where another session shows the same writable folder without this protection, or a program of the host moves such a folder, a hidden file can show at its new place, and a new entry can take the old one. A new file at the old place is visible in the running session, and so is a folder that no list names and that the host moves into a listed one. Another session with weaker lists can also copy a hidden file to a new name, so the weakest open session decides for a shared folder. A session of an agent with stricter lists can also move a hidden file with its folder to a place that the lists of another agent open, and a later session of that agent can then read it, or write it where they open it for writing. The same limits hold for each rule of another spec that hides a path or shows it read-only. The user documentation states these limits. It advises to keep the `!` lines in the configuration, with the folder in front, where they hold for each session, to end the open sessions after a change that closes a path, and to move no folder that holds a secret, or into a listed folder, while a session runs. Where a git path of the default layout, or a configuration or catalog file, is a link into a folder that the session can write, and a program of the host replaces the file behind it, such as `git config`, a command can possibly write the new file. The host or the next session then trusts it. The user documentation states this risk, and advises to change such a file only while no session can write its folder.

Where a configuration or catalog file, a git path of the default layout, which is `~/.gitconfig`, the git folder, or an entry of the default layout in it, also in a real folder among them, or a path that a line with no wildcard hides is reached through links, this rule covers each link on the way and the place at the end. The jail hides that place for a hidden path, and shows it read-only for each other one. Where `~/.gitconfig` or the git folder is missing at a place of the host that the session can write, with a link at any step of the way or not, the start stops with exit code 78. The same holds for an entry of the default layout in the git folder that is a link to nothing at such a place. The private home folder of a session is no such place. The message names the missing path, says whether to create an empty file or an empty folder, and says that a session with that place closed starts too. The program creates none of them itself. The user documentation says that `git config --global` writes into `~/.gitconfig` once that file exists. Where a part of such a path inside the writable folder is a symbolic link, the start stops with exit code 78 and names the path, because a command can point the link to another place. The same holds for a path that is writable itself, for a path that a line of `show` or a `!` line of `write` names with no wildcard, and for the path of a projects folder as `jail.projects` writes it. Each file that `tokens:secret-file-is-hidden-in-the-jail` hides, except the two login files of git, counts here like a path that a line with no wildcard hides. Its path is the whole way, from the path as the configuration or the agent file writes it, over each link, to the real file. For a login file of an agent, this holds only where the file is not missing, by `tokens:secret-file-is-hidden-in-the-jail`. For each of these files, a link also counts below a folder of `jail.projects`, or below a place that a line of `write` in the configuration or in any agent or tool file opens, wherever the session starts. For the stop at a link on the way to a secret file, a line of `write` with a wildcard behind a folder counts for the whole folder above its first segment with a wildcard, at its real place, also where it matches nothing. So `~/*.log` and `~/a*/b/` count for the home folder. A line with no folder in front, such as `target/`, `*.log`, or `**/cache/out/`, counts for each folder whose real path matches it, at any depth, also where the line does not open it. A `!` line adds no place, and makes no counted folder smaller. Wherever the session starts, a link also counts below each folder of the sessions that any agent or service file names, in use or not, at its real place: `clients/<agent>/<name>` or `clients/<service>/<name>`. A link at or below the path that such a file names as a key does not count for this reason. The folder `clients/` as a whole does not count. The same places and lines count for a link on the way to the data folder and the state folder of the program. Such a link counts below a `!` line and in a folder of `jail.protected` too. For each of them, one such link of several on the path is enough, and a link beside the main checkout of the session counts too. The one exception is a line of `write` that opens a projects folder itself or a path inside it: a link below that folder stops nothing for it, by `jail:links-stay-links`, and the same holds for a login file that an agent file shows, which that rule names. Where the way to a projects folder goes through a link, and `jail.projects` holds only its real place, a line of `write` with no wildcard that goes through a second link below that folder can still stop the start with exit code 78: it opens nothing, and the way out is to name the folder in `jail.projects` as the line does, such as `~/Projects`, or to take the line out. A link that the session cannot change on the host stops nothing, except one on the way to a secret file, or to the data folder or the state folder of the program, that counts wherever the session starts, as stated above, a link below a projects folder in the path of another folder of `jail.projects`, or one for which `jail:links-stay-links` stops the start, and that rule holds, also where the link leads to a read-only place. The link of an entry in the git folder counts as such a link where the git folder itself is reached through no link in a writable place, because each session keeps that folder closed for writing. This lifts neither the stop for an entry that is a link to nothing, nor a stop of `tokens:secret-file-is-hidden-in-the-jail`. A link that no such path goes through stops nothing either, also where it leads to a projects folder. A link in a folder of `jail.protected`, below a folder that a line opens for writing, can still count as one that the session can change: for the folders of agents-bunker itself, the start then stops with exit code 78, `agents-bunker setup` skips the path, and the user moves the link or takes the line out. For a path of `show`, `write`, or `jail.projects`, the message names the link, its real place, the line to change, and the way out in one line: to write the real place there, or, where a list opens the folder of the link for writing, to open only the parts of it that do not hold the link. For the data folder and the state folder of the program, it names the path and the link, and says to find out who made the link, and if the user made it, to end the sessions, to stop the gateway, and to move the real folder to the place of the link, so that no copy stays at the old place. For a file that is hidden as a secret, it names the path, the link, and the place to which the link leads, and two ways out: to write the real place there, or to move the link to a place that does not count for this stop. For such a file and for these two folders, it also says: `A line of write with a wildcard counts for the whole folder before it, and one with no folder in front for each folder that matches.` For a login file that an agent file hides, the first way is an own agent file of the same name with the real place. Otherwise a session can point the link to another place, or put its own folder above it, and the next session can read the file at its real place where a list opens it, because nothing names it any more. Each message, except that for the data folder and the state folder of the program, says to make sure first that the link leads to the right place. Where the configuration has no `jail.projects`, it shows the line to add, `jail.projects = [...]` with the real place. Otherwise a later session can read private files behind a changed link, or get the variables of another project. The user documentation says that both can still happen with a link that is not below a projects folder, in two cases: a session already runs when the user adds the link, or a session changed the link before that.

The lines of `write` that open a projects folder itself or a path inside it, except for a link on the way to that folder, and the files that `write-set:git-hooks-stay-protected` and `write-set:protected-files-join-the-guard` protect, follow `SPEC-write-set.md` in place of this rule. A path that a `!` line closes there and a folder of `jail.protected` follow this rule. The state folder and the data folder of agents-bunker count as hidden folders of the configuration. The program creates both with the mode 0700 before each start, also where no agent file in use names `session.folders`. Where it cannot, the start stops by `jail:failed-start-runs-nothing`, and stderr names the path. A folder that is there already keeps its mode. The user documentation says that a link such as `~/.local/share` or `~/.local/state`, together with a line of `write` such as `~/*.log`, stops each start. The way out is to write the line with a folder in front of the wildcard, such as `~/logs/*.log`, or to end each open session, to stop the gateway and each other program that uses the folder, and then to move the real folder to the place of the link.

#### Scenario: A git file behind a link

- GIVEN `~/.gitconfig` is a link to `~/Projects/dotfiles/gitconfig`, and a session starts in `~/Projects/dotfiles`
- WHEN a command writes to that file, and then renames it
- THEN both fail, and `git config user.name` gives the value of the host

#### Scenario: A link above a missing git folder

- GIVEN `~/.config` is a link to `~/Projects/dotfiles/config`, which holds no `git`, and a session starts in `~/Projects/dotfiles`. A second host has no `~/.gitconfig` and no `~/.config/git`
- WHEN the user runs `agents-bunker run -- true`, creates an empty `~/.config/git` on the host, and runs it again. On the second host, the user runs it, and then again with `~/` under `jail.write`
- THEN the first exit code is 78, and stderr names `~/.config/git` and an empty folder, and the second one is 0. On the second host, the first exit code is 0, the second one is 78, and that host still has no git file and no git folder there

#### Scenario: A renamed parent folder

- GIVEN `~/.local/state/foo` is writable and holds `a`, and `~/.local/state/foo/a/run` is protected and missing. A tool file in use opens `~/.tool/` for writing, `jail.write` is `["~/.tool/prod/"]`, `jail.show` is `["!*.key"]`, and `~/.tool/prod/keys` holds `a.key`. In the second part, `jail.write` is `["/demo/", "!hooks"]`, `jail.show` is `["/demo/sub/hooks/"]`, and `/demo/sub/hooks` exists
- WHEN a command writes to `~/.local/state/foo`, renames `~/.local/state/foo/a`, writes to `~/.local/state/foo/a/run`, and moves `~/.tool/prod/keys` to `~/.tool/keys`. In the second part, an agent renames `/demo/sub`, and then writes a new `/demo/sub/hooks/h`
- THEN the first write passes, the rename and the second write fail, and no session can read `a.key`. In the second part, both fail, and the host has no such file

#### Scenario: A repository around a closed path

- GIVEN `~/Projects/group/sub/bar` is a repository, and `jail.write` is `["~/Projects/group/"]`. In each of the first four parts, one path in it is closed: the file `.git/private` by its path in a `!` line of `jail.show`, the folder `.git/run` with the file `kept` by `jail.protected`, the file `.git/a.key` by `!*.key` under `show` in a tool file in use that has `~/Projects/group/sub/bar/` under `write`, or the file `.tool/s` by its path in a `!` line of `jail.show`, with `.tool` in `jail.protected_project_files`. In the fifth part, no line closes a path in it
- WHEN a command in `~/Projects/foo` renames `~/Projects/group/sub` to `~/Projects/group/m`. In the second part, it then creates `.git/run` at the old place where it is missing, and writes to `kept` in it. In the first, the third, and the fourth part, a second session searches `~/Projects/group` for the `README.md` of the repository, and `~/Projects/group` and `~/Projects/foo` for the content of the closed file. In the fifth part, a second session writes to `config` and to a new file in `hooks`, both in `~/Projects/group/m/bar/.git`
- THEN only the fifth rename passes. Each second session finds the `README.md`, and not the content of the closed file. On the host, each closed file is at its old place and unchanged. Both writes in `m/bar/.git` fail, `config` is unchanged, and `hooks` has no new file

#### Scenario: A path that is closed in two ways

- GIVEN `jail.write` opens `~/work/`, and a `!` line closes a path below `~/work/sub`, with a file there. In each part, one more thing protects that path, a place in it, or a path beside it: a folder of `jail.protected`, a projects folder, a folder of agents-bunker itself, a second `!` line with the full path, a `!` line of `jail.write` with no inner slash, or the git folder of a repository, and there the first `!` line has the full path
- WHEN a command renames `~/work/sub`, and then writes a file of its own at the closed path
- THEN each rename fails, and on the host each closed file is at its place and unchanged

#### Scenario: A listed path that is a link

- GIVEN `~/.local/state/foo` is writable, a line protects `~/.local/state/foo/run`, closes it for writing, or hides it, and an agent replaced it with a symbolic link to `~/private`
- WHEN the user runs `agents-bunker run -- true`, and then an agent whose agent file alone opens `~/.local/state/foo` for writing and names that path under `show`
- THEN each exit code is 78, and stderr names `~/.local/state/foo/run`, and the second time also `~/private` and both ways out

#### Scenario: A hidden login that is a link

- GIVEN a list hides `~/.foo/login`, which is a link to `~/Projects/dotfiles/foo/login`, and the session cannot write in `~/Projects/dotfiles`
- WHEN a command reads `~/Projects/dotfiles/foo/login`
- THEN the read does not give the login

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=jail::read_only_inside_writable) | test(=jail::git_settings_in_the_repository_of_the_session_stay) | test(=jail::message_on_a_changed_link_names_the_way_out) | test(=jail::missing_place_that_a_session_can_write_stops_the_start) | test(=jail::renamed_folder_hides_and_protects_as_before) | test(=jail::closed_path_in_a_git_folder_keeps_its_repository_in_place) | test(=jail::hidden_file_in_a_repository_stays_closed_to_the_next_session) | test(=jail::path_closed_in_two_ways_stays_in_place)'`

### `jail:variables-can-name-folders` — A variable can name a folder

Where a list names an environment variable in place of a path, the jail MUST use the folder that the variable holds when the session starts. Where it is unset or empty, an `XDG` variable of [the configuration contract](./SPEC-config/interface-contract.md#configuration-keys) has its default, and each other variable adds nothing. The user documentation says that a `!` line then hides nothing where the variable has no default. Where the value is a relative path or holds a `..` part, the start stops with exit code 78 and names the variable, also when the folder does not exist. Where a missing folder stops the start by `jail:missing-path-is-handled-by-its-kind`, the message names the variable and its value. No message prints the value of a variable that no list names. Only the value in the environment of the caller counts, and never one of `jail.env`, of `projects."<folder>".env`, or of a file that a session can write. The user documentation advises to write a full path in a list, or a variable that the starting command itself sets, as a wrapper with login groups does. A variable that a loader can take from a project does not belong there, because such a loader does not always ask again when a file of the project changes. Such a value can then also change which programs start on the host, and this limit exists without the program.

#### Scenario: A caller picks the state folder

- GIVEN an agent file holds `$CODEX_HOME/` under `write`, and the caller sets it to `/srv/state/7`. In the second part, `jail.write` holds `$TOOL_DIR/`, and the caller sets it to `/srv/state/../private`
- WHEN the session starts in each part
- THEN the jail shows `/srv/state/7` writable. In the second part, the exit code is 78, and stderr names `TOOL_DIR`

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=jail::variables_can_name_folders) | test(=jail::only_the_caller_names_a_writable_folder)'`

### `jail:host-sockets-are-closed` — The sockets of the desktop and the key agents are closed

The jail MUST remove each variable that names a socket of ssh-agent, gpg-agent, D-Bus, X11, or Wayland, and show none of those socket files. Where the kernel can scope abstract sockets, which is from Linux 6.12, the jail also closes each abstract socket that a process outside made, such as one of an X server. The user documentation names four limits. Where such a variable names a link to nothing in a folder that the session sees, a socket that comes to that place later is open to the session. A command can then use the keys of an SSH agent there. An older kernel, or one with Landlock off, leaves the way of the abstract sockets open, but only with `manage`, because a session with `see` does not start there. A service that is reached only over such a socket does not work in a session. A session can connect to each other socket file that a program of the host keeps in a folder that the session sees, also where the folder is read-only. No command in the jail can use the key store of the Linux kernel. The jail refuses the system calls `add_key`, `request_key`, and `keyctl` in each form that the processor has, such as the 32-bit form and the x32 form on x86_64. A refused call fails with `Function not implemented`, and the process goes on. A program in a form that the jail does not know does not run. The user documentation says that a tool that keeps its keys there does not work in a session, such as `keyctl` and Kerberos with a ticket cache of the type `KEYRING`. It also names each form of a processor on which no test of this refusal ran. Where the jail cannot set up this refusal, the session does not start, by `jail:failed-start-runs-nothing`.

#### Scenario: A loaded ssh key

- GIVEN on an x86_64 host, `ssh-add -l` lists a key, and the session keyring of the caller holds another one
- WHEN a command in the jail runs `ssh-add -l`, and then reads the other key by its number, once with the 64-bit form of `keyctl` and once with the 32-bit form
- THEN the first cannot reach an agent, both reads fail with `Function not implemented`, and the process goes on

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=jail::host_sockets_are_closed) | test(=jail::key_store_of_the_kernel_is_closed)'`

### `jail:network-and-processes-are-shared` — The network and the process table are those of the host

The jail MUST share the network and the process table of the host, and keep its shared memory private. A process that a command leaves behind can go on after the session, and it then keeps the private `/tmp` of the session in memory for as long as it runs. The user documentation says so, and that the user ends such a process on the host, by its number. Each jail has a user namespace of its own. So a session can open neither the environment, the memory, the root folder, the current folder, nor an open file of a process outside its own jail. The start commands of these processes stay visible. The user documentation says so, and advises to put no secret into a command line. With `jail.processes` at its default `see`, a command can send a signal only to a process of its own session, which can include the `agents-bunker` that started it. The user documentation says that a command can still end its own session, and another program of the user through the limit of processor time. It also says that a tool that takes a refused signal for an ended process can be wrong, and that the way out is `manage`. With `manage`, a command can send a signal to each process of the user, on the host and in another jail. So it can end other programs of the user, for example with `pkill`, and unsaved work in them is then lost. The user documentation says so, and names the safe form: end a process by its number, and never by its name. The value of `projects."<folder>".processes` replaces the one of `jail.processes` for that project, and a start inside the jail keeps the mode of the session. Where the kernel cannot scope signals, a start with `see` stops by `jail:failed-start-runs-nothing`. The program tests this ability and not the version. stderr names the cause, which is a kernel before Linux 6.12 or Landlock that is off, and `manage` as the way out. The check `jail-starts` uses the mode of `jail.processes` and names the same.

#### Scenario: A server and two processes outside the jail

- GIVEN a server of the user listens on `127.0.0.1:9000`, and the test started one process on the host and one in a second jail
- WHEN a command in the jail opens that address, starts a process of its own, reads the link `/proc/<pid>/ns/user` of all three processes, and sends SIGTERM to each. `projects."~/Projects/bar".processes` is `manage`, and a command in a session in `~/Projects/bar` then sends SIGTERM to the first two
- THEN the address answers, the first two reads fail with `Permission denied`, and the third one passes. The first two signals fail with `Operation not permitted`, and each other one ends its process

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=jail::network_and_processes_are_shared) | test(=jail::processes_outside_the_jail_are_closed)'`

### `jail:jail-ends-with-its-parent` — The jail ends with its parent

When the process that started the jail ends, the jail MUST end the command. After a signal of `jail:stop-signal-reaches-the-command`, the command keeps its 30 seconds, also when that process ended.

#### Scenario: A killed parent

- GIVEN a session runs with no terminal
- WHEN the parent process is killed
- THEN no process of the command that the jail started directly is left

Verify: `cargo nextest run --test acceptance -E 'test(=jail::jail_ends_with_its_parent)'`

### `jail:configuration-sets-variables` — The configuration sets variables in the jail

Where the configuration, the started agent file, or a tool file or service file in use sets a variable, the jail MUST give it to the command. For the login variable of the started agent, `agents:token-variable-is-handed-over` holds. For a variable under `session.folders` of an agent file, `agents:sessions-have-a-folder-of-their-own` and `agents:listed-agents-open-in-each-session` hold. The user documentation says to set neither such a variable nor the login variable of an agent under `jail.env` or `projects."<folder>".env`, because a login can then be gone at the end of the session, and a token stays readable: each command can read the configuration file in the jail. It names `logins.<agent>` as the better place for a token. Where two of them set the same variable, the configuration of the user wins. If two catalog files set it to different values, the program rejects the configuration and names both. An agent file and the one that it extends count as one file. No program that agents-bunker starts on the host, such as `bwrap`, `git`, or the command of a secret source, starts with a variable of the configuration or of a catalog file. So no such variable changes which code runs on the host. Each program that agents-bunker starts on the host runs in the folder `/`, because a session can write the folder of the caller. This holds also for what the gateway, `setup`, and `doctor` start, and for a program that such a program starts itself. The one exception is `bwrap`, which starts the session. agents-bunker puts no value of a variable, also none of the caller, into a start command, because each session can read these commands. A path that the jail shows or hides, and one that `{$NAME}` names in `args` of an agent file, can stand there, also where a variable holds the same path. A variable of `projects."<folder>".env` reaches each session of that project, its linked worktrees included, and no session of another project. The project of a session is the `context.project` of `agents-bunker config list --json`, so a linked worktree of a repository with a separate git folder is a project of its own. A place that only one side names never counts, by `config:context-comes-from-the-folder`.

#### Scenario: A project value

- GIVEN `projects."~/Projects/foo".env` sets `TEST_SERVER`, and sets `LD_LIBRARY_PATH` to the full path of `~/Projects/foo/lib`, which no list names, and where an earlier session wrote a library that `bwrap` would load, and the caller of the first two sessions sets `SESSION_NAME`
- WHEN a session starts in that folder, one in its linked worktree `~/Projects/foo@fix`, and one in `~/Projects/bar`, which reads the start commands of the host while the other two run
- THEN only the first two have both variables of the project, nothing of the library ran outside the jail, the third one finds no value of the three variables, and `bwrap` started with no variables

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=jail::configuration_sets_variables) | test(=jail::variables_stay_off_the_host)'`

### `jail:variables-of-the-caller-pass` — The variables of the caller pass

When a session starts, the jail MUST give the command each variable of the caller, except `SSH_ASKPASS`, `SSH_ASKPASS_REQUIRE`, `GIT_ASKPASS`, and those of `jail:host-sockets-are-closed`, `agents:token-variable-is-handed-over`, and `jail.remove_env`. For a variable under `session.folders` of an agent file, `agents:sessions-have-a-folder-of-their-own` holds. Where the caller and the configuration or a catalog file set the same variable, the caller loses, except that the git settings of `services:clones-stay-unchanged` join those of the caller. For a login token, `tokens:agent-login-has-a-source` holds. Where the session gets no other value, `GIT_ASKPASS` is empty and `GIT_TERMINAL_PROMPT` is `0`, so git starts no prompt program and fails at once where it needs a login. The user documentation says that git itself asks for no password in a session, and that `jail.env` can set these variables: `GIT_TERMINAL_PROMPT` to `1` for a user who wants the prompt, and `GIT_ASKPASS` for one whose program gives a token with no screen. A secret that the shell of the user holds, and that the user did not list, reaches the agent. The user documentation says so. `bwrap` starts with no variables, neither of the configuration nor of the caller. The user documentation says that a variable of the caller still counts for agents-bunker itself, and for how it finds a program by `PATH`, and advises to name no folder there that a session can write.

#### Scenario: A session manager passes a value

- GIVEN a caller sets `SESSION_NAME`, `jail.remove_env` holds `MY_KEY`, which is also set, and the caller sets `SSH_ASKPASS`, `SSH_ASKPASS_REQUIRE`, and `GIT_ASKPASS` to a path that does not exist
- WHEN the caller runs `agents-bunker run -- env`, and then `git ls-remote` in a session for a server on the loopback network that wants a login. It then runs `env` in one more session, with its own `GIT_TERMINAL_PROMPT=1`, and with `GIT_ASKPASS` under `jail.env` set to a second path that does not exist
- THEN the first output holds `SESSION_NAME`, an empty `GIT_ASKPASS`, and `GIT_TERMINAL_PROMPT=0`, and none of `MY_KEY`, `SSH_ASKPASS`, and `SSH_ASKPASS_REQUIRE`. git fails at once with `terminal prompts disabled`, and names no missing program. The last output holds `GIT_TERMINAL_PROMPT=1` and the second path

Verify: `cargo nextest run --test acceptance -E 'test(=jail::variables_of_the_caller_pass)'`
