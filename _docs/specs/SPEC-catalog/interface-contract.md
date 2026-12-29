# Catalog interface contract

The public interface of `SPEC-catalog.md`.

## Commands and flags

| Command                      | Flag or argument | Value                                   | Default    | Rule                                         |
| ---------------------------- | ---------------- | --------------------------------------- | ---------- | -------------------------------------------- |
| `agents-bunker catalog list` | `[kind]`         | `services`, `tools`, `agents`, `checks` | every kind | `catalog:list-shows-each-entry`              |
| `agents-bunker catalog view` | `<kind>/<name>`  | an entry                                | required   | `catalog:every-entry-is-a-readable-file`     |
| `agents-bunker catalog view` | `--shipped`      | none                                    | off        | `catalog:user-file-replaces-the-shipped-one` |

## File formats

### `services/<name>.toml`, `tools/<name>.toml`, `agents/<name>.toml`

- Encoding and syntax: UTF-8 TOML
- Folder of the user files: the configuration folder
- Schema: [service file](../SPEC-services/interface-contract.md#file-formats), [tool file](../SPEC-tools/interface-contract.md#file-formats), and [agent file](../SPEC-agents/interface-contract.md#file-formats)
- Rule: `catalog:new-entry-needs-no-new-program`

| Field              | Type    | Required | Meaning                                                                                        |
| ------------------ | ------- | -------- | ---------------------------------------------------------------------------------------------- |
| `version`          | integer | yes      | The format of the file, `1`                                                                    |
| `description`      | string  | yes      | One sentence for `catalog list`                                                                |
| `shipped_checksum` | string  | no       | The SHA-256 of the shipped file without this field, which `catalog view` adds. A copy keeps it |

### `checks/credentials.toml`

- Encoding and syntax: UTF-8 TOML, with the fields above
- Rule: `doctor:jail-shows-no-secret`

| Field     | Type           | Required | Meaning                                                       |
| --------- | -------------- | -------- | ------------------------------------------------------------- |
| `paths`   | list of tables | yes      | `{ path, reason }`, each path that holds a credential         |
| `sockets` | list of tables | yes      | `{ path, reason }`, each socket that gives access to the host |

### `checks/unsaved-files.toml`

- Encoding and syntax: UTF-8 TOML, with the fields above
- Rule: `safeguard:lists-name-only-what-a-save-leaves-out`

| Field       | Type            | Required | Meaning                                                                |
| ----------- | --------------- | -------- | ---------------------------------------------------------------------- |
| `secrets`   | list of strings | yes      | Lines in the syntax of `.gitignore` for files that often hold a secret |
| `generated` | list of strings | yes      | Lines in the same syntax for folders that a tool creates again         |

## Machine output

### `agents-bunker catalog list --json`

- Stream: stdout
- Format: one JSON object with `entries[]`
- Rule: `catalog:list-shows-each-entry`

| Field              | Type           | Always present | Meaning                                    |
| ------------------ | -------------- | -------------- | ------------------------------------------ |
| `entries[].kind`   | string         | yes            | `services`, `tools`, `agents`, or `checks` |
| `entries[].name`   | string         | yes            | The name of the file without `.toml`       |
| `entries[].origin` | string         | yes            | `shipped` or `user`                        |
| `entries[].path`   | string or null | yes            | The path of a user file, or null           |
| `entries[].in_use` | boolean        | yes            | The configuration uses the entry           |
