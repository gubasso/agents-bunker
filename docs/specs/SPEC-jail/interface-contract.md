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

| Path                                                                                                            | Access                                                                                                                                                                              |
| --------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `/usr`, `/etc`, `/var`, `/sys`, `/opt`, `/nix`, and `/bin`, `/sbin`, `/lib`, `/lib64`                           | read-only                                                                                                                                                                           |
| `/proc`                                                                                                         | the process table of the host                                                                                                                                                       |
| `/dev`                                                                                                          | a small private set: `null`, `zero`, `full`, `random`, `urandom`, `tty`, `pts`, and `shm`                                                                                           |
| `/tmp`, `/run`, `$XDG_RUNTIME_DIR`, and the home folder                                                         | empty, private, and writable                                                                                                                                                        |
| `/run/current-system`, the programs of a NixOS host                                                             | read-only                                                                                                                                                                           |
| `~/.gitconfig`, and `config`, `ignore`, `attributes`, `hooks`, and `allowed_signers` in `$XDG_CONFIG_HOME/git/` | read-only                                                                                                                                                                           |
| `$XDG_CONFIG_HOME/agents-bunker/` and the program itself                                                        | read-only                                                                                                                                                                           |
| `$XDG_STATE_HOME/agents-bunker/`                                                                                | only `saves/`, writable                                                                                                                                                             |
| `$XDG_DATA_HOME/agents-bunker/`                                                                                 | only the folders in `clients/` that `session.folders` of each enabled service and of each agent file in use names, writable. One with a path as its key stands at that path instead |

Each private folder has the mode 0700, a masked one included. What a session writes into a private folder is gone when the session ends.

## Configuration keys

| Key               | Type             | Default | Allowed values                                                                                                    | Rule                                   |
| ----------------- | ---------------- | ------- | ----------------------------------------------------------------------------------------------------------------- | -------------------------------------- |
| `jail.read_only`  | list of paths    | `[]`    | paths                                                                                                             | `jail:user-extends-the-layout`         |
| `jail.writable`   | list of paths    | `[]`    | paths outside `jail.projects`. An entry `{ path, kind = "file" }` names a file, which setup creates empty         | `jail:user-extends-the-layout`         |
| `jail.hidden`     | list of paths    | `[]`    | paths                                                                                                             | `jail:user-extends-the-layout`         |
| `jail.protected`  | list of paths    | `[]`    | folders inside a writable path. A file in the place of one stops the start with exit code 70, and stderr names it | `jail:read-only-inside-writable`       |
| `jail.masked`     | list of tables   | `[]`    | `{ path, keep }`, where `keep` lists subfolders                                                                   | `jail:masked-folder-keeps-named-parts` |
| `jail.remove_env` | list of strings  | `[]`    | variable names                                                                                                    | `jail:variables-of-the-caller-pass`    |
| `jail.env`        | table of strings | `{}`    | variable names and values                                                                                         | `jail:configuration-sets-variables`    |

## Environment variables

| Variable             | Read when                                | Default when unset            | Rule                            |
| -------------------- | ---------------------------------------- | ----------------------------- | ------------------------------- |
| `AGENTS_BUNKER_JAIL` | each command, and set to `1` in the jail | the command counts as outside | `jail:two-marks-prove-the-jail` |

The jail removes `SSH_AUTH_SOCK`, `GPG_AGENT_INFO`, `DBUS_SESSION_BUS_ADDRESS`, `DISPLAY`, `WAYLAND_DISPLAY`, and `XAUTHORITY`, by `jail:host-sockets-are-closed`.

## Facts about bwrap

These facts serve `jail:run-returns-the-status-of-the-command`, `jail:failed-start-runs-nothing`, `tokens:secret-file-is-hidden-in-the-jail`, `jail:read-only-inside-writable`, `jail:host-sockets-are-closed`, and `jail:network-and-processes-are-shared`. They come from a measurement with bubblewrap 0.13.1.

- When the command does not exist or is not executable, and when the jail cannot be built, `bwrap` exits with 1.
- With `--json-status-fd`, it then writes no `exit-code`, but it can still write `child-pid`.
- For a command that it cannot start, stderr holds `execvp <command>:` and the reason `No such file or directory` or `Permission denied`.
- A bind over one file ends when a process of the host replaces that file with a rename. The jail then shows the new file. A private folder over the whole folder stays when the host changes entries in it. It ends when the host renames or replaces the folder itself.
- A command in the jail can rename a writable folder that holds a read-only bind. A new folder with the old name is then writable, and its files reach the host. Linux refuses the rename and the removal with `Device or resource busy` when the folder is itself a mount point, for example a bind of the folder onto itself. The refusal also holds in a user namespace that the command creates.
- `mv` of a file across such a bind passes, because it copies the file. `git mv` and `git worktree move` across such a bind fail, because git does not copy.
- `bwrap` refuses a bind onto a symbolic link with `Can't mount on symlink destination`, and then starts nothing. A bind of the target shows the target in the jail, also when no list opens it.
- The line `NoNewPrivs` in `/proc/self/status` shows whether a command can gain new privileges. With the value 1, the setuid bit and file capabilities give nothing, and each child inherits the value. This comes from the documentation of the kernel. The value in the jail is not measured, so the test of `jail:layout-has-safe-defaults` starts where it is 0.
- With `--unshare-user`, `bwrap` gives the jail a user namespace of its own, or it does not start. Without that option, a `bwrap` with the setuid bit can start a jail that has none, and `--unshare-user-try` allows the same. A start with the setuid bit is not measured.
- Linux refuses a command in such a jail the access to each process of the host and of another jail. By the manual of Linux, the link `/proc/<pid>/ns/user` needs the same check as the environment, the root folder, the current folder, and the open files, which is `PTRACE_MODE_READ_FSCREDS`. So a test reads the link and opens none of these. The memory needs `PTRACE_MODE_ATTACH_FSCREDS`. The step that refuses a process of another user namespace is the same in both, and each other step can only refuse more. The test does not show the memory. In one jail of this form, 1553 of 1556 visible processes were refused, and the other 3 belonged to the session. `/proc/<pid>/cmdline`, which holds the start command, stays readable. This comes from Linux 7.3.10.
- A command in the jail keeps the session keyring of the caller. With a new session keyring, it can still link the user keyring by its number and then read a key in it. With `--seccomp <fd>` and a filter that refuses `add_key`, `request_key`, and `keyctl`, each search, each read, and each link fails. A filter of the 64-bit form alone leaves the 32-bit form open. With both refused, another 32-bit program still runs. The filter also refuses the x32 form, on a kernel that has no x32 calls itself. `crun` stops when the answer to a refused call is `EPERM`, and goes on when it is `ENOSYS`. This comes from Linux 7.3.10 on x86_64.
