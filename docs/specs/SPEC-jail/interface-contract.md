# Jail interface contract

The public interface of `SPEC-jail.md`.

## Commands and flags

| Command             | Flag or argument               | Value                     | Default        | Rule                                           |
| ------------------- | ------------------------------ | ------------------------- | -------------- | ---------------------------------------------- |
| `agents-bunker run` | `[--] <command> [argument...]` | a command                 | required       | `agents:arguments-reach-the-command-unchanged` |
| `agents-bunker run` | `--profile`                    | the name of an agent file | by the command | `agents:profile-is-chosen-by-name-or-command`  |

## Exit codes

| Code                            | Meaning                                              | Rule                                         |
| ------------------------------- | ---------------------------------------------------- | -------------------------------------------- |
| `64`                            | No command, or a wrong flag                          | `program:exit-codes-are-fixed`               |
| `70`                            | The jail did not start, and no command ran           | `jail:failed-start-runs-nothing`             |
| `78`                            | The configuration holds an error, and no command ran | `write-set:bad-pattern-stops-the-start`      |
| 128 plus the number of a signal | The signal ended the command                         | `jail:run-returns-the-status-of-the-command` |
| each other code                 | The status of the command                            | `jail:run-returns-the-status-of-the-command` |
| `126`, `127`                    | The command is not executable, or does not exist     | `jail:run-returns-the-status-of-the-command` |

## Default layout

The jail shows each path that exists, by `jail:layout-has-safe-defaults`:

| Path                                                                                                            | Access                                                                                                                                                                                                                                                                                                                                                                                                                          |
| --------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `/usr`, `/etc`, `/var`, `/sys`, `/opt`, `/nix`, and `/bin`, `/sbin`, `/lib`, `/lib64`                           | read-only                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `/var/lib/systemd/coredump`, `/var/crash`, and `/var/spool/abrt`                                                | not visible, also where a line opens one of them or a folder above, because a dump of a program can hold its secrets. Where one is a link, the place behind it is hidden too. A host that lacks one gets no message                                                                                                                                                                                                             |
| `/var/log/journal`                                                                                              | not visible, because it can hold the variables of a program that crashed, and what a program of the user wrote there. It acts as `!/var/log/journal/` before the first line of `jail.show`, so a line there for this folder or for one above opens it. A host that lacks it gets no message                                                                                                                                     |
| `/proc`                                                                                                         | the process table of the host                                                                                                                                                                                                                                                                                                                                                                                                   |
| `/dev`                                                                                                          | a small private set: `null`, `zero`, `full`, `random`, `urandom`, `tty`, `pts`, and `shm`                                                                                                                                                                                                                                                                                                                                       |
| `/tmp`, `/run`, `$XDG_RUNTIME_DIR`, and the home folder                                                         | empty, private, and writable                                                                                                                                                                                                                                                                                                                                                                                                    |
| `/run/current-system`, the programs of a NixOS host                                                             | read-only                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `~/.gitconfig`, and `config`, `ignore`, `attributes`, `hooks`, and `allowed_signers` in `$XDG_CONFIG_HOME/git/` | read-only                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `$XDG_CONFIG_HOME/agents-bunker/` and the program itself                                                        | read-only                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `$XDG_STATE_HOME/agents-bunker/`                                                                                | not visible: a session sees nothing there, by `program:state-folder-is-closed`                                                                                                                                                                                                                                                                                                                                                  |
| `$XDG_DATA_HOME/agents-bunker/`                                                                                 | only the folders in `clients/` that `session.folders` of each enabled service and of each agent file that is in use and counts by `agents:listed-agents-open-in-each-session` names, writable. One with a path as its key stands at that path instead. Where an agent file names `login.token_env`, the folder of its login file is empty and read-only where a token hides the file, by `agents:token-variable-is-handed-over` |

Each private folder has the mode 0700, a hidden one included. What a session writes into a private folder is gone when the session ends.

## File formats

### A line of `show` or `write`

- Encoding and syntax: one string of a TOML list, in `config.toml`, in an agent file, or in a tool file
- Rule: `jail:user-extends-the-layout`

The user documentation starts with this example, and a test starts a session with it. It shows a folder, hides a part of it and a pattern, and opens a folder for writing with one read-only file in it:

```toml
[jail]
show = ["~/.config/tool/", "!~/.config/tool/secrets/", "!*.key"]
write = ["~/work/", "!~/work/run.sh"]
```

| Form                   | Meaning                                                                                   |
| ---------------------- | ----------------------------------------------------------------------------------------- |
| `~/a`, `/a`, `$NAME/a` | One place, from the home folder, the root, or the folder of a variable                    |
| `a`, `*.key`           | A name with no start and no inner slash, at each depth                                    |
| `**/docs/a.key`        | A path at each depth                                                                      |
| `a/`                   | A folder only. For a line with no wildcard, a link to a folder counts too                 |
| `*`, `?`, `[abc]`      | Any run of characters, one byte, or one byte of these characters, inside one path segment |
| `**`                   | A whole segment that matches any number of folders, zero included                         |
| `\`                    | Takes the next character as it is                                                         |
| `!a`                   | Closes the path, and everything under it                                                  |

A character outside ASCII, such as `é`, has more than one byte, so no single `?` or `[...]` matches it, also not `[!a]`. The user documentation says so, and says to use `*` for such a character.

A line that matches at each depth acts only inside the folders that a line with a start opens in the same file. In the configuration, it also acts inside `jail.projects`. A folder that the configuration and a catalog file both open counts for each of them. So `*.md` alone opens nothing. The user documentation says that a line such as `!*.key` does not act in a folder that only a shipped agent file or tool file opens. The reason is that a line such as `!*.pem` can otherwise hide the list of certificates that a tool needs. The way out is the form with a start, such as `!~/.tool/**/*.key`. The user documentation says to begin each line of `write` that opens a path with a folder, such as `~/logs/*.log`, because a line that begins with a wildcard or a plain name matches in each opened folder. A line with an inner slash and none of these starts, such as `docs/a.key`, is outside the grammar. So is one with a tab, an empty segment, a `.` or `..` segment, or a `**` inside a segment, and one that names the root itself. A part of a path that ends in a `\` with no character to take is outside the grammar too, also before a `/`, and the message names `\\` as the way out. So is a line with a `[` that no `\` takes and that starts no valid `[...]`, such as `*.k[ey` or `*[z-a]`, and the message names `\[` as the way out. The part of a line from its first wildcard on cannot hold both a `{` or `}`, escaped or not, and a `[`, escaped or not, or an escaped backslash `\\`. For a line with no start, this part is the whole line. A line with both in this part stops the start, and the message names `?` or `*` as the way out. In each other line, a brace means the character itself, such as in `~/a/{b}*` and `~/a/{b}[c]`. A line counts as one with a wildcard where it holds `*`, `?`, or `[...]`, or has no start. A character that a `\` takes is no wildcard, so `~/a/x\*y` has none. Spaces at the end of a line do not count, as in `.gitignore`, except one that a `\` takes.

The search for the matches of a `!` line enters each folder, `.git` included, except a hidden folder of which the session sees no part. Where it cannot see the whole content of a folder, that folder counts as a match, so it is closed as a whole. Examples are a folder with no right to list it, one with no right to enter it, and any other error. A folder that goes away during the search is no such case. The session starts, and one warning on stderr names the number of these folders, the first one, the reason, and the way out, which is to give the right back before the start. The user documentation says why such a folder is closed: a session can take a right away and give it back later. The user documentation says that git reports a branch with a name such as `x.key` as broken in a session with the line `!*.key`, because the branch is a file in `.git`. The way out is the later line `.git/`.

The search for a line that opens a path in `write` enters no `.git`, `node_modules`, `target`, or `.direnv` folder, no folder that this line matched, and no folder that it cannot read.

## Configuration keys

| Key               | Type             | Default | Allowed values                                                                                                    | Rule                                    |
| ----------------- | ---------------- | ------- | ----------------------------------------------------------------------------------------------------------------- | --------------------------------------- |
| `jail.show`       | list of strings  | `[]`    | lines                                                                                                             | `jail:user-extends-the-layout`          |
| `jail.write`      | list of strings  | `[]`    | lines                                                                                                             | `jail:user-extends-the-layout`          |
| `jail.protected`  | list of paths    | `[]`    | folders inside a writable path. A file in the place of one stops the start with exit code 70, and stderr names it | `jail:read-only-inside-writable`        |
| `jail.remove_env` | list of strings  | `[]`    | variable names                                                                                                    | `jail:variables-of-the-caller-pass`     |
| `jail.env`        | table of strings | `{}`    | variable names and values                                                                                         | `jail:configuration-sets-variables`     |
| `jail.processes`  | string           | `see`   | `see` or `manage`                                                                                                 | `jail:network-and-processes-are-shared` |

## Environment variables

| Variable             | Read when                                | Default when unset            | Rule                            |
| -------------------- | ---------------------------------------- | ----------------------------- | ------------------------------- |
| `AGENTS_BUNKER_JAIL` | each command, and set to `1` in the jail | the command counts as outside | `jail:two-marks-prove-the-jail` |

The jail removes `SSH_AUTH_SOCK`, `GPG_AGENT_INFO`, `DBUS_SESSION_BUS_ADDRESS`, `DISPLAY`, `WAYLAND_DISPLAY`, and `XAUTHORITY`, by `jail:host-sockets-are-closed`.

## Facts about bwrap

These facts serve `jail:user-extends-the-layout`, `jail:run-returns-the-status-of-the-command`, `jail:failed-start-runs-nothing`, `tokens:secret-file-is-hidden-in-the-jail`, `jail:read-only-inside-writable`, `jail:host-sockets-are-closed`, `jail:network-and-processes-are-shared`, and `jail:configuration-sets-variables`. They come from a measurement with bubblewrap 0.13.1.

- When the command does not exist or is not executable, and when the jail cannot be built, `bwrap` exits with 1.
- With `--json-status-fd`, it then writes no `exit-code`, but it can still write `child-pid`.
- For a command that it cannot start, stderr holds `execvp <command>:` and the reason `No such file or directory` or `Permission denied`.
- A bind over one file ends when a process of the host replaces that file with a rename. The jail then shows the new file. A private folder over the whole folder stays when the host changes entries in it. It ends when the host renames or replaces the folder itself.
- A command in the jail can rename a writable folder that holds a read-only bind. A new folder with the old name is then writable, and its files reach the host. Linux refuses the rename and the removal with `Device or resource busy` when the folder is itself a mount point, for example a bind of the folder onto itself. The refusal also holds in a user namespace that the command creates.
- An empty file that is bound read-only over a file hides it. The hidden file stays hidden after a rename of its folder and after a move in the same writable folder. `mv` into another writable folder copies the folder with an empty file, and ends with `Device or resource busy` for the hidden one. `rm -rf` of its folder removes the other files, and fails with the same text at the hidden one. The content on the host does not change.
- `bwrap` takes at most 9000 arguments. One hidden file needs 3, one entry that stays read-only in a writable folder needs 3, and each variable for the command needs 3 more. So about 2750 hidden files fit beside the default layout with 165 variables, and one less for each more variable. The arguments of the command count too. The number of other visible files does not count, except beside a secret file in an open folder.
- `mv` of a file across such a bind passes, because it copies the file. `git mv` and `git worktree move` across such a bind fail, because git does not copy.
- `bwrap` refuses a bind onto a symbolic link with `Can't mount on symlink destination`, and then starts nothing. A bind of the target shows the target in the jail, also when no list opens it.
- The variables in the environment of `bwrap` also count for `bwrap` itself, because the loader of Linux reads some of them. With `LD_LIBRARY_PATH` set to a folder that a session can write, a library in it runs on the host at the next start, before the jail exists. `LD_PRELOAD` is another such variable and is not measured. `bwrap` also starts with no variables at all, the one of the Nix store and the one in `/usr/bin`, and the command still gets its variables. This comes from Linux 7.3.10.
- The line `NoNewPrivs` in `/proc/self/status` shows whether a command can gain new privileges. With the value 1, the setuid bit and file capabilities give nothing, and each child inherits the value. This comes from the documentation of the kernel. The value in the jail is not measured, so the test of `jail:layout-has-safe-defaults` starts where it is 0.
- With `--unshare-user`, `bwrap` gives the jail a user namespace of its own, or it does not start. Where root runs `bwrap`, `--unshare-user-try` can start a jail that has none. A `bwrap` with the setuid bit does not start and says `setuid use of bubblewrap is not supported`. Both facts come from the public source of 0.12.0 and are not measured.
- Linux does not let a command in such a jail open the environment, the memory, the root folder, the current folder, and the open files of each process of the host and of another jail. It does not refuse a signal by itself. This is not measured. By the manual of Linux, the link `/proc/<pid>/ns/user` needs the same check as the environment, the root folder, the current folder, and the open files, which is `PTRACE_MODE_READ_FSCREDS`. So a test reads the link and opens none of these. The memory needs `PTRACE_MODE_ATTACH_FSCREDS`. The step that refuses a process of another user namespace is the same in both, and each other step can only refuse more. The test does not show the memory. In one jail of this form, 1553 of 1556 visible processes were refused, and the other 3 belonged to the session. `/proc/<pid>/cmdline`, which holds the start command, stays readable. This comes from Linux 7.3.10.
- With the signal scope of Landlock, a signal to a process outside the scope fails with `Operation not permitted`, also the signal 0. With `see`, the program sets the scope only on the part of itself that starts `bwrap`. So a command can send a signal to that part and to the `bwrap` of its own session, and end or stop that session. A signal to the number of `agents-bunker` does not reach the program. With the scope on the whole program, ctrl-z leaves the terminal with no prompt where a script with no `exec` starts the session and the command stops its whole process group. A signal to a number with no process fails with `No such process`. A signal from outside reaches a process in the jail. The scope does not refuse a change of a resource limit: `prlimit` on the processor time of a process outside passes, and the kernel then ends that process with SIGKILL. This comes from Linux 7.3.10. That the scope exists from Linux 6.12 comes from the documentation and is not measured.
- A command in the jail connects to a socket file of a program outside the jail and gets its answer. This holds for a socket in the git folder of the project where the session starts, and in the one of another project, which the session can only read. So a read-only place does not stop a connection. The measurement used a made-up socket in `.git/annex/ssh/`, and no SSH connection.
- A command in the jail keeps the session keyring of the caller. With a new session keyring, it can still link the user keyring by its number and then read a key in it. With `--seccomp <fd>` and a filter that refuses `add_key`, `request_key`, and `keyctl`, each search, each read, and each link fails. A filter of the 64-bit form alone leaves the 32-bit form open. With both refused, another 32-bit program still runs. The filter also refuses the x32 form, on a kernel that has no x32 calls itself. `crun` stops when the answer to a refused call is `EPERM`, and goes on when it is `ENOSYS`. This comes from Linux 7.3.10 on x86_64.
