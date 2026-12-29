# Storage interface contract

The public interface of `SPEC-storage.md`.

## Configuration keys

| Key                                | Type    | Default                    | Allowed values                                                                                                                                                      | Rule                                         |
| ---------------------------------- | ------- | -------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------- |
| `services.<name>.remote`           | string  | required                   | the name of a remote in the configuration of rclone, `:`, and optionally a path that does not start with `//`, such as `cloud-crypt:backup`. No other form is valid | `storage:any-remote-of-rclone`               |
| `services.<name>.rclone_config`    | path    | the default file of rclone | a file                                                                                                                                                              | `storage:storage-secrets-stay-on-the-host`   |
| `services.<name>.encrypted`        | boolean | `true`                     | `false` accepts a remote with no encryption                                                                                                                         | `storage:remote-is-encrypted`                |
| `services.<name>.permanent_delete` | boolean | `false`                    | `true` deletes with no hidden copy                                                                                                                                  | `storage:delete-hides-where-the-storage-can` |
| `services.<name>.allow.read`       | boolean | `true`                     | `true`, `false`                                                                                                                                                     | `storage:delete-is-refused-by-default`       |
| `services.<name>.allow.write`      | boolean | `true`                     | `true`, `false`                                                                                                                                                     | `storage:delete-is-refused-by-default`       |
| `services.<name>.allow.delete`     | boolean | `false`                    | `true`, `false`                                                                                                                                                     | `storage:delete-is-refused-by-default`       |

## Machine output

### `http://127.0.0.1:<port>/`

- Stream: HTTP with WebDAV
- Format: the user name `agents-bunker` and the password `agents-bunker`, as basic authentication
- Rule: `storage:storage-is-a-local-webdav-address`

A request with no login gets the status 401.
