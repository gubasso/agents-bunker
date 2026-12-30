# Storage interface contract

The public interface of `SPEC-storage.md`.

## Configuration keys

| Key                                | Type    | Default                               | Allowed values                                                                                                                                                      | Rule                                         |
| ---------------------------------- | ------- | ------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------- |
| `services.<name>.remote`           | string  | required                              | the name of a remote in the configuration of rclone, `:`, and optionally a path that does not start with `//`, such as `cloud-crypt:backup`. No other form is valid | `storage:any-remote-of-rclone`               |
| `services.<name>.rclone_config`    | path    | `$XDG_CONFIG_HOME/rclone/rclone.conf` | a file                                                                                                                                                              | `storage:storage-secrets-stay-on-the-host`   |
| `services.<name>.encrypted`        | boolean | `true`                                | `false` accepts any other remote                                                                                                                                    | `storage:remote-is-encrypted`                |
| `services.<name>.permanent_delete` | boolean | `false`                               | `true` deletes with no hidden copy                                                                                                                                  | `storage:delete-hides-where-the-storage-can` |
| `services.<name>.allow.read`       | boolean | `true`                                | `true`, `false`                                                                                                                                                     | `storage:delete-is-refused-by-default`       |
| `services.<name>.allow.write`      | boolean | `true`                                | `true`, `false`                                                                                                                                                     | `storage:delete-is-refused-by-default`       |
| `services.<name>.allow.delete`     | boolean | `false`                               | `true`, `false`                                                                                                                                                     | `storage:delete-is-refused-by-default`       |

## An encrypted remote

This section serves `storage:remote-is-encrypted`. A remote counts as encrypted only where its own section in the configuration of rclone holds these settings. Where a setting is absent, the default of rclone counts.

| Setting                     | Value                           |
| --------------------------- | ------------------------------- |
| `type`                      | `crypt`                         |
| `no_data_encryption`        | `false`, the default            |
| `filename_encryption`       | `standard`, the default         |
| `directory_name_encryption` | `true`, the default             |
| `password2`                 | present, because it is the salt |

A remote of another type does not count, also where it leads to an encrypted one.

## Machine output

### `http://127.0.0.2:<port>/`

- Stream: HTTP with WebDAV
- Format: the user name `agents-bunker` and the password `agents-bunker`, as basic authentication
- Rule: `storage:storage-is-a-local-webdav-address`

A request with no login gets the status 401. `agents-bunker service test` sends `PROPFIND /` with `Depth: 0` and the fixed login. The status 207 shows that the remote answers.
