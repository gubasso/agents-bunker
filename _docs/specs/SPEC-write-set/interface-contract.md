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

The grammar has no `?`, no `[...]`, no backslash, no `.` or `..` segment, no `**` inside a segment, no two `**` segments in a row, and no empty segment. A pattern never names the root or the home folder itself. The expansion enters no `.git`, `node_modules`, `target`, or `.direnv` folder, and no folder that an earlier pattern matched. An exclusion cuts no hole into a broader match: `~/a/**` matches the folder `~/a/b` as a whole, and a later `!~/a/b/**` leaves `~/a/b` writable.

## Configuration keys

| Key                            | Type            | Default          | Allowed values                    | Rule                                       |
| ------------------------------ | --------------- | ---------------- | --------------------------------- | ------------------------------------------ |
| `jail.projects`                | list of paths   | `["~/Projects"]` | folders                           | `write-set:projects-are-read-only`         |
| `jail.write_projects`          | list of strings | `[]`             | patterns                          | `write-set:patterns-open-more-folders`     |
| `jail.protected_project_files` | list of strings | `[]`             | paths relative to a main checkout | `write-set:protected-files-join-the-guard` |
