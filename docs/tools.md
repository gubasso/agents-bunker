# Tools

A tool file tells the program what one development tool needs in the jail: its paths, its variables, and its git settings. The program ships nine: `direnv`, `nix`, `uv`, `cargo`, `prek`, `just`, `git-annex`, `dvc`, and `rclone`. This page states how to list a tool, what each file opens, and which risks remain. [The jail](./jail.md) states the rest of the view.

## List a tool

Name each tool that your sessions use in `~/.config/agents-bunker/config.toml`:

```toml
tools = ["direnv", "nix", "uv", "cargo", "prek", "just"]
```

Then run `agents-bunker setup --yes`, which creates the folders of the caches. Each session, in each project, then gets the paths, the variables, the client files, and the git settings of these files. A client file is a file that the program makes for the sessions, apart from your own file at the same place.

A tool file starts nothing. For example, `agents-bunker run -- env` in a project with an `.envrc` shows no variable of that file. Start direnv yourself, such as with `direnv exec . <command>`.

`agents-bunker catalog view tools/uv` prints a file. To change it, copy it to `~/.config/agents-bunker/tools/uv.toml` and edit the copy.

- A value under `env` of a tool file that starts with `~/` or with a variable, such as `$XDG_CACHE_HOME/foo`, is a path. If the variable is not set, the program leaves the value out.
- A value that you set under `jail.env` stays as you write it, and it wins over the tool file.
- If two tool files set one variable to different values, the start stops with exit code 78 and names both. The same holds for a tool file and the [agent file](./agents.md) of the command.

If a tool needs its login file in a session, open the file with a line of `jail.show`, or with one of `jail.write` where the tool renews the login itself. Each session can then read that login.

The files `git-annex`, `dvc`, and `rclone` have the kind `large-files`. The entry `large_files.tool` of a project names such a tool, and `tools` cannot. No session opens these three files yet, because the program has no gateway yet. The risks below exist today all the same.

## Caches of the sessions

The files `uv`, `cargo`, `prek`, and `nix` give the sessions caches of their own in `~/.cache/agents-bunker/`, or below `$XDG_CACHE_HOME`. They stay for the next session. The reason is that a cache can hold a program that the host starts later. The cache of Nix holds results of earlier evaluations, and a changed one can possibly lead the host to another build.

| File    | Variables of the sessions     | Read-only from the host                                              |
| ------- | ----------------------------- | -------------------------------------------------------------------- |
| `uv`    | `UV_CACHE_DIR`, `UV_TOOL_DIR` | the interpreters in `~/.local/share/uv/python`                       |
| `cargo` | `CARGO_HOME`                  | `~/.cargo/bin`, `~/.cargo/config.toml`, and `~/.rustup`              |
| `prek`  | `PREK_HOME`                   | none                                                                 |
| `nix`   | `NIX_CACHE_HOME`              | `nix.conf` in `~/.config/nix`                                        |

The cost is a second download and more disk space, because each of these tools uses one cache only.

The sessions of all projects share these caches. So a package that one session changed there can reach the environment of another project, which you then start on the host. To avoid this, let the host build its own environment.

### The interpreters of uv

A session uses the interpreters of uv from the host and installs none. One can be missing, for example when a project changes its `.python-version` to a version that the host does not have. uv 0.14.0 then stops with this message:

```text
error: No interpreter found for Python 3.12.1 in managed installations or search path

hint: A managed Python download is available for Python 3.12.1, but Python downloads are set to 'never'
```

Install the version on the host, one time for all projects:

```bash
uv python install <version>
```

### The settings of uv

A session does not see your settings of uv in `~/.config/uv`, because they can hold a password, such as one in the address of an index. So these settings do not count in a session. If the sessions need them, open the file with a line of `jail.show`. Each session can then read each password in it:

```toml
[jail]
show = ["~/.config/uv/uv.toml"]
```

### Hard links of uv

On the host, uv can put a hard link to its cache into the environment of a project, where the file system cannot clone a file. A session that changes such a file then changes the cache of the host too. To avoid this, set `UV_LINK_MODE=copy` in your shell.

## Tokens in the settings of Nix and cargo

A session can read a token in these places:

- Under `access-tokens` in `~/.config/nix/nix.conf`. The jail shows this file, and no other file of its folder.
- In `/etc/nix/netrc`, and in a file that `/etc/nix/nix.conf` names, where your user can read them.
- In `~/.cargo/config.toml`.

For Nix, keep the tokens in a file of their own, and name it in `nix.conf`. Nix goes on where that file is missing, as in a session:

```text
!include tokens.conf
```

Also add the path of that file to `doctor.credential_paths`. This key has no effect yet. For a file in `/etc/nix`, add a `!` line to `jail.show`, or give the file a mode that your user cannot read.

For cargo, use `cargo login` on the host. It keeps the token in a file that the jail does not show. In a session, `cargo login` writes into `CARGO_HOME`, which each session reads.

## The Nix daemon

`nix` in a session uses the socket of the Nix daemon, with the rights of your user. A user in `trusted-users` of `nix.conf` is as good as root there, and so is each session of this user. Take your user out of that list, and also each group of your user. This comes from the manual of Nix and is not measured.

## direnv

In a session, direnv trusts each `.envrc` that the session can see. This includes a file that you never allowed on the host, one that you refused there, and one in a folder above the project. Such a file gets the variables of the session and can do there what each command can do. The list of allowed files of the host stays as it is, so direnv on the host still asks.

The sessions have settings and a layout cache of their own. A layout is the folder in which direnv keeps the environment of a project. Your files count in this way:

- The `direnvrc` and the `lib/*.sh` files in `~/.config/direnv` load. A session can read each value in the `direnvrc` and in the folder `lib`, and no other file of `~/.config/direnv`.
- Your `direnv.toml` does not count.
- `~/.direnvrc`, the older place, does not load. Move it to `~/.config/direnv/direnvrc`.
- If an `.envrc` defines the function `direnv_layout_dir`, that function wins, and the layout goes where it says. If your `direnvrc` defines it, the layout still goes to the cache of the sessions. A variable with this name has no effect.

These facts come from a measurement with direnv 2.38.2.

## git-annex

These commands and logins need care:

- `git annex initremote` and `git annex enableremote` fail in a session, because `.git/config` is read-only. Run them on the host.
- git-annex refuses a local address until `annex.security.allowed-ip-addresses` names it. The file `git-annex` sets `127.0.0.2 127.0.0.3` for its sessions. In your shell, set it yourself.
- git-annex makes the `.git` of a linked worktree a symbolic link. So a session in the worktree cannot write the git folder by itself, and a session in the main checkout cannot write the worktree. For the first one, name the main checkout in `jail.write`. For the second one, name the worktree there.

### Stored logins

git-annex on the host keeps the logins of its remotes in `.git/annex/creds`, and a session can read them there. The better way out is to store no login in the repository:

1. Run `git config --global annex.cachecreds false` on the host.
2. Delete the files in `.git/annex/creds`.
3. Give the login in variables, and list these variables in `jail.remove_env`.

The other way out is a line that hides the folders:

```toml
[jail]
show = ["!**/.git/annex/creds/"]
```

This line has limits:

- Each start searches for such folders. A folder that comes during a session is open until the next one.
- The line covers a linked worktree whose main checkout is in a folder of `jail.projects`.
- It does not cover a submodule or a bare repository. Write a line with the path of that folder.

No line closes a login that a remote with `embedcreds=yes` keeps in the branch `git-annex`. Each session and each person with the repository can read such a login, unless it is encrypted to a GPG key.

### Open SSH connections

While git-annex on the host runs, its open SSH connections have their sockets in `.git/annex/ssh`. A session that sees the folder can use such a connection to run commands on that server, also in a project that it can only read. A command of git-annex closes its connections at its end. The assistant of git-annex can hold one open for as long as it runs.

The first way out is to disable the cache of these connections on the host:

```bash
git config --global annex.sshcaching false
```

git-annex then makes more connections, is slower, and can ask for a password more than once. Start each running command and assistant again after the change, because it keeps its socket. A value in the `.git/config` of a repository wins over this setting.

The second way out is the line `!**/.git/annex/ssh/` under `jail.show`, with the limits of the line for `creds`. So a folder that git-annex makes after the start of a session stays open until the next one. The setting has no such gap.

The use of such a connection and the effect of the setting are not measured.

## DVC

A session reads a password in `.dvc/config.local` of a project and in `/etc/xdg/dvc/config`. These lines hide the two files, with each other setting in them:

```toml
[jail]
show = ["!**/.dvc/config.local", "!/etc/xdg/dvc/config"]
```

The limits of [a hidden file](./jail.md#hide-a-folder-in-place-of-a-file) hold here. With a storage service of `agents-bunker`, no secret has to be in these files. The program has no gateway yet, so this way does not work today.
