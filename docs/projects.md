# Projects

A session writes the repository in which it starts, and it reads the other projects. This page states what a session can write in the folders of `jail.projects`, how to open or protect more, and which risks remain. [The jail](./jail.md) states the rest of the view.

## What a session writes

The default of `jail.projects` is `["~/Projects"]`. The folders in that list are read-only, except for these places:

- The start folder.
- The main checkout and the git folder of its repository, and each linked worktree of it. So a session in a linked worktree can commit, and it can also change the main checkout.
- New entries beside the main checkout, such as a new worktree `../foo@new`. Each entry that is already there stays read-only.
- Each path that a line of `jail.write` opens, also for a start outside a repository. [Open and close paths](./jail.md#open-and-close-paths) states the form of a line.

Such a line opens only what exists at the start. A folder that you create later opens in the next session.

A line that names a folder of `jail.projects` itself, such as `~/Projects/`, opens the whole folder from each start, with each project in it. A line that starts above it, such as `~/` or `~/*/`, opens nothing in the projects. To open them all, name the projects folder. A path that `write` of a catalog file names opens in the same way.

`.envrc` of the project is writable. The loader in your shell decides whether to load a changed file. To keep it read-only, [add it to a list](#protect-more-files-of-a-project).

## Where a session can start

Start a session in a folder of `jail.projects`, or in a folder that a list opens. Elsewhere, the start stops with exit code 70. In a folder of `jail.projects` itself, a session can write only what a line of `jail.write` opens.

The home folder and `/tmp` are private and empty in a session, and their files are gone at the end. So a session does not start there.

Never add the home folder, `/tmp`, or a folder above your projects to `jail.projects`. This opens everything in it.

## Repositories with parts in several places

A session can change the files that lead from a worktree to its repository. So a place outside the checkout counts only where both sides name each other. If the `.git` file of the start folder leads to a place that does not name it back, the session can write there only where a line of `jail.write` opens it. The start then prints the file and the place.

- If you moved a worktree, first make sure that the place is the right repository. Then run `git worktree repair` in the worktree.
- If you made the repository with `git init --separate-git-dir`, open its git folder with a line of `jail.write`.
- If the main checkout is outside `jail.projects`, git does not work in a session in its worktree, because the data of the repository is absent there. Move the repository into the projects.

This has three limits:

- A session can make a folder above the project a repository, or a worktree of a repository with no main checkout in it. The next session in the project can then write in that whole folder.
- A session can replace the project with a link to a neighbor. The next session that you start there can then write in the neighbor.
- If you delete the folder of a linked worktree by hand, its repository still names it. A session of a neighbor can create that folder again. A session that you start there then gets the variables of the repository and can write in it. Remove a worktree with `git worktree remove`, or run `git worktree prune` after a removal by hand.

## New entries beside a project

Two risks come from the right to create entries beside the main checkout:

- A session can replace a symbolic link there. If a line of `jail.show` with no wildcard or a folder of `jail.projects` goes through such a link, the start stops with exit code 78. [A link](./jail.md#a-link) states the other cases.
- Some tools look for files in the folders above a project. They can take a file that a session of a neighbor created there.
  - The settings of an agent such as OpenCode, and `.cargo/config.toml`, can start a command on the host in each neighbor project.
  - The instruction files of Claude Code, pi, and OpenCode can tell an agent what to do. This weighs more where the agent runs with no questions, because nothing then stands between the text and a command.

To keep new entries away from the neighbors, give the repository a folder of its own, such as `~/Projects/foo.ws/foo`.

## Git in a session

`.git/config` is read-only in a session. So set one-time git settings and remotes on the host.

Git saves the remote branch of a new branch in `.git/config`, and it cannot do so in a session. This has these effects:

- A plain `git push` sends a new branch to a branch with the same name. Each session gets the git setting `push.default` = `current` for this.
- With `git push -u` or `push.autoSetupRemote`, the push reaches the remote. Git also prints that it cannot write `.git/config`.
- `git status` compares with no remote branch.
- A plain `git pull` needs the name of the remote and the branch, such as `git pull origin fix`.

A `push.default` in a file, such as `~/.gitconfig`, does not count in a session. To use another value, set it in the variables of your shell:

```bash
export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=push.default GIT_CONFIG_VALUE_0=nothing
```

## Git on the host is not safe in such a project

The jail keeps `.git/hooks` and `.git/config` read-only in each main checkout that a session can write, and it creates a missing `.git/hooks`. The same holds for `hooks` and `config` of a bare repository with a linked worktree. [A repository inside another checkout](#a-repository-inside-another-checkout) has this protection only in some cases. If a part of such a path is a symbolic link, the start prints the path and does not protect it.

A line of `jail.write` can name only a part of the `.git` folder of another main checkout, such as `.git/hooks/`, `.git/config`, or `.git/*`. It opens that part, and a session can then change what git on the host starts. If a line opens the checkout or its `.git` folder too, the protection wins.

This stops only a direct change of these files. A session has other ways to make git on the host start a command. A plain `git status` on the host can start a command of the session, or bring a private file into the project. The same holds for [git-annex](./tools.md#git-annex). Run git inside the jail in each project that a session can write:

```bash
agents-bunker run -- git status
```

These are examples of the other ways:

- A command can replace a symbolic link in the path.
- A command can rename `.git` or a folder above it, and create a new one.
- A command can create `.git/commondir`, which sends git to the hooks and the configuration of another folder.
- A linked worktree has no such protection, because git could then not remove it.
- A repository that comes into an open folder during a session, for example through `git clone`, has no protection until the next session.
- If a program of the host replaces `.git/config`, the new file is writable until the session ends.
- The git folder of a submodule has no protection, also where the session starts in the submodule.
- [A repository inside another checkout](#a-repository-inside-another-checkout) can have no protection.
- The file `config.worktree` has none. Git reads it where the repository turned on `extensions.worktreeConfig`, for example through `git sparse-checkout`. A session cannot turn this on where `.git/config` is protected.
- The search for repositories below a line of `jail.write` enters no `node_modules`, `target`, or `.direnv` folder. A repository in such a folder has no protection. The main checkout of the start folder has it wherever it stands.
- A session can write `hooks` and `config` of an open bare repository with no linked worktree. Git on the host then uses them.

### A repository inside another checkout

To protect a repository inside another checkout, name it in a line of `jail.write` with its full path and no wildcard, such as `~/Projects/foo/in/`. The checkout around it can also be a linked worktree. The jail protects the inner repository only in these cases:

- The session starts in it, or in one of its linked worktrees.
- A line of `jail.write` with a full path and no wildcard names it, its `.git` folder, or a folder between it and the checkout around it.

A line that opens the whole checkout around it, such as `~/Projects/foo/`, does not count. A line for a folder above, such as `~/Projects/`, does not count either. The same limit holds for a bare repository with a linked worktree.

Without the protection, an agent that you start in the inner repository outside the jail can run a hook from a settings file that a session changed.

## Logins in the files of a project

A session reads each login that these files hold:

- `.git/config`: a token in the address of a remote, a password in `http.proxy`, and a header in `http.extraHeader`.
- `pyproject.toml` and `uv.lock`: a login in a direct address.

For git, use one of two ways out:

- A credential helper of git.
- A service of `agents-bunker`, where the session needs no login in the address. The program has no gateway yet, so this way does not work today.

## Protect more files of a project

Each agent file lists the project files through which its agent starts commands, such as `.claude/settings.json`. The jail keeps these files read-only in each main checkout that a session can write. This holds in each session, whichever agent runs. A [repository inside another checkout](#a-repository-inside-another-checkout) has this protection only in the cases that its section names. To protect more files, name them in the configuration, as paths from the main checkout:

```toml
[jail]
protected_project_files = [".envrc", ".claude/skills"]
```

This has two limits:

- A listed file that is missing at the start is not protected. The program does not create it.
- A command can rename the folder of the file and create a new one.

If a part of the path is a symbolic link, the start prints the path and does not protect it.
