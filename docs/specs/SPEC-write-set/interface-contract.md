# Write set interface contract

The public interface of `SPEC-write-set.md`.

## File formats

### A pattern of `jail.write_projects`

- Encoding and syntax: one string of a TOML list
- Rule: `write-set:patterns-open-more-folders`

| Form        | Meaning                                                                             |
| ----------- | ----------------------------------------------------------------------------------- |
| `~/a`, `/a` | Each pattern starts with `~/` or `/`, after an optional `!`                         |
| `*`         | Any run of characters inside one path segment                                       |
| `**`        | A whole segment that matches any number of folders, zero included                   |
| `a/`        | A folder only                                                                       |
| `!a`        | Removes the path, and everything under it, from the matches of the earlier patterns |

The grammar has no `?`, no `[...]`, no backslash, no tab, no `.` or `..` segment, no `**` inside a segment, no two `**` segments in a row, and no empty segment. A pattern never names the root or the home folder itself. The expansion enters no `.git`, `node_modules`, `target`, or `.direnv` folder, no folder that the same pattern matched, and no folder that a later `!` pattern removes. A pattern can match in a folder that an earlier `!` pattern removed. An exclusion cuts no hole into a broader match: `~/a/**` matches the folder `~/a/b` as a whole, and a later `!~/a/b/**` leaves `~/a/b` writable.

## Configuration keys

| Key                            | Type            | Default          | Allowed values                    | Rule                                       |
| ------------------------------ | --------------- | ---------------- | --------------------------------- | ------------------------------------------ |
| `jail.projects`                | list of paths   | `["~/Projects"]` | folders                           | `write-set:projects-are-read-only`         |
| `jail.write_projects`          | list of strings | `[]`             | patterns                          | `write-set:patterns-open-more-folders`     |
| `jail.protected_project_files` | list of strings | `[]`             | paths relative to a main checkout | `write-set:protected-files-join-the-guard` |

## Facts about git

These facts serve `write-set:session-writes-its-repository`. They come from a measurement with git 2.56.1.

- The `.git` file of a linked worktree holds `gitdir: <git folder>/worktrees/<name>`. The file `gitdir` of that entry holds the path of the `.git` file. Both paths are relative when the worktree was made with `--relative-paths`.
- The `.git` file of a submodule names a folder in `.git/modules` of the outer repository. In a linked worktree, that folder is in `.git/worktrees/<name>/modules` instead. The `core.worktree` in its configuration names the folder of the submodule.
- A repository made with `git init --separate-git-dir` has no such name back, so a pattern must open its git folder.
- git stores the real path of a worktree when it makes one. When a folder above becomes a link later, the entry keeps the old path, and git still works there.
- `git worktree repair` in a worktree writes the path of that worktree into the entry that its `.git` file names, with no question.
- `git rev-parse` and `git worktree list` follow a changed `.git` file, a link, a `commondir` file, and `core.worktree` with no check that both sides agree.
