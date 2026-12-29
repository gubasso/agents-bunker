# Write set interface contract

The public interface of `SPEC-write-set.md`.

## Configuration keys

| Key                            | Type            | Default          | Allowed values                    | Rule                                       |
| ------------------------------ | --------------- | ---------------- | --------------------------------- | ------------------------------------------ |
| `jail.projects`                | list of paths   | `["~/Projects"]` | folders                           | `write-set:projects-are-read-only`         |
| `jail.protected_project_files` | list of strings | `[]`             | paths relative to a main checkout | `write-set:protected-files-join-the-guard` |

## Facts about git

These facts serve `write-set:session-writes-its-repository`. They come from a measurement with git 2.56.1.

- The `.git` file of a linked worktree holds `gitdir: <git folder>/worktrees/<name>`. The file `gitdir` of that entry holds the path of the `.git` file. Both paths are relative when the worktree was made with `--relative-paths`.
- The `.git` file of a submodule names a folder in `.git/modules` of the outer repository. In a linked worktree, that folder is in `.git/worktrees/<name>/modules` instead. The `core.worktree` in its configuration names the folder of the submodule.
- A repository made with `git init --separate-git-dir` has no such name back, so a line of `jail.write` must open its git folder.
- git stores the real path of a worktree when it makes one. When a folder above becomes a link later, the entry keeps the old path, and git still works there.
- `git worktree repair` in a worktree writes the path of that worktree into the entry that its `.git` file names, with no question.
- `git rev-parse` and `git worktree list` follow a changed `.git` file, a link, a `commondir` file, and `core.worktree` with no check that both sides agree.
