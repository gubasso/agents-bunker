# Storage Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`storage:storage-is-a-local-webdav-address` — A storage service is a local WebDAV address](#storagestorage-is-a-local-webdav-address--a-storage-service-is-a-local-webdav-address)
  - [`storage:any-remote-of-rclone` — The user names any remote](#storageany-remote-of-rclone--the-user-names-any-remote)
  - [`storage:storage-secrets-stay-on-the-host` — The storage login stays on the host](#storagestorage-secrets-stay-on-the-host--the-storage-login-stays-on-the-host)
  - [`storage:remote-is-encrypted` — A remote must be encrypted](#storageremote-is-encrypted--a-remote-must-be-encrypted)
  - [`storage:delete-is-refused-by-default` — A delete is refused by default](#storagedelete-is-refused-by-default--a-delete-is-refused-by-default)
  - [`storage:delete-hides-where-the-storage-can` — An allowed delete keeps a hidden copy](#storagedelete-hides-where-the-storage-can--an-allowed-delete-keeps-a-hidden-copy)
  - [`storage:permissions-cover-a-whole-remote` — The permissions cover a whole remote](#storagepermissions-cover-a-whole-remote--the-permissions-cover-a-whole-remote)
  - [`storage:write-is-stored-before-the-answer` — A write is stored before the answer](#storagewrite-is-stored-before-the-answer--a-write-is-stored-before-the-answer)

<!--TOC-->

## Purpose

How an agent copies large files to and from a storage service with no login and no encryption key. The large file tool of a project belongs to `SPEC-tools.md`. The configuration keys and the address are in [the interface contract](./SPEC-storage/interface-contract.md).

## Requirements

### `storage:storage-is-a-local-webdav-address` — A storage service is a local WebDAV address

Where a service uses the template `storage`, the gateway MUST serve its remote as WebDAV on the port of the service.

The user name and the password of that address are fixed values that are no secret.

#### Scenario: Copy a file

- GIVEN `services.nextcloud` is a storage service with an encrypted remote, and the gateway starts with the variable of rclone that turns off the encryption of names for this remote
- WHEN a session puts a file with a real `;` in its name at the address and gets it again
- THEN both files are equal, and the name of the file in the storage is encrypted

Verify: `cargo nextest run --test acceptance -E 'test(=storage::storage_is_a_local_webdav_address)'`

### `storage:any-remote-of-rclone` — The user names any remote

The program MUST serve the remote that `remote` names in the rclone configuration of the user.

#### Scenario: A storage kind that the program does not know

- GIVEN the rclone configuration holds a remote of an unusual kind
- WHEN the user sets `remote` to it and `encrypted = false`
- THEN the service works, and no catalog file changed

Verify: `cargo nextest run --test acceptance -E 'test(=storage::any_remote_of_rclone)'`

### `storage:storage-secrets-stay-on-the-host` — The storage login stays on the host

The jail MUST hide the rclone configuration that a storage service uses, by `tokens:secret-file-is-hidden-in-the-jail`.

This is the file of `rclone_config`. The program gives its path to rclone in each call, because rclone by itself looks in more than one place, and the jail hides only the file of this path. The user documentation says to set `rclone_config` where the file is in another place.

#### Scenario: Read the encryption key

- GIVEN a storage service is enabled, and `jail.show` opens the folder of the rclone configuration of the user
- WHEN a command in the jail reads that file, and reads it again after a program of the host replaced it
- THEN the file does not exist there, both times

Verify: `cargo nextest run --test acceptance -E 'test(=storage::storage_secrets_stay_on_the_host)'`

### `storage:remote-is-encrypted` — A remote must be encrypted

If the remote of a storage service is not encrypted and `encrypted` is not `false`, then the program MUST reject the configuration and name the key.

A remote counts as encrypted only where it encrypts the content, the file names, and the folder names, and has a salt. The [interface contract](./SPEC-storage/interface-contract.md#an-encrypted-remote) names the settings of rclone. The message names each part that is missing. It says that a change of these settings makes the files that are already in the remote unreadable. The user documentation says that a later change of `filename_encoding`, of the password, or of the salt makes the files that are already there unreadable through that remote, and that `agents-bunker doctor` does not name it. With `encrypted = false`, the program accepts any other remote. Where the program cannot read the configuration of rclone, the check `storage-encrypted` fails and names the file. It also names `RCLONE_PASSWORD_COMMAND` as one possible way out, and does not find out if the file is encrypted.

Only that file decides the settings. So the program starts rclone, also for a check, with no variable whose name begins with `RCLONE_`, because rclone prefers such a variable to an entry of the file. The one exception is `RCLONE_PASSWORD_COMMAND`. The program also gives rclone no option that turns off its check of a certificate. The file of the user can turn it off, and the user documentation says so. The user documentation says that the settings of rclone belong in its file, because the program ignores each other variable of rclone. It also says that an encrypted configuration file of rclone needs `RCLONE_PASSWORD_COMMAND`, which names a command that prints its password, that a relative path in this command or in that file does not work, and that a gateway that systemd runs does not get a variable that only a shell sets.

#### Scenario: A plain remote

- GIVEN `remote` names a remote with no encryption
- WHEN the user runs `agents-bunker doctor storage`
- THEN the exit code is 78, and the output names `services.<name>.encrypted`

#### Scenario: A remote with a part missing

- GIVEN `remote` names a remote of the type `crypt` with no `password2`, and with `directory_name_encryption = false`
- WHEN the user runs `agents-bunker doctor storage`, and again with `encrypted = false`
- THEN the first exit code is 78, and the output names the salt and the folder names, and the second run does not name them

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=storage::remote_is_encrypted) | test(=storage::remote_with_a_part_missing_is_not_encrypted)'`

### `storage:delete-is-refused-by-default` — A delete is refused by default

Where no setting allows it, the gateway MUST refuse to delete a stored file, and allow each read and each write.

A move and an overwrite of a file count as a write, because a large file tool needs both to store a file.

#### Scenario: Drop a file from the remote

- GIVEN a storage service with its defaults
- WHEN an agent stores a file with its large file tool and then removes it from the remote
- THEN the first passes, and the second fails with the name of the setting `delete`

Verify: `cargo nextest run --test acceptance -E 'test(=storage::delete_is_refused_by_default)'`

### `storage:delete-hides-where-the-storage-can` — An allowed delete keeps a hidden copy

Where `delete` is allowed and the storage can keep hidden versions, the gateway MUST only hide the file, unless `permanent_delete` is `true`.

The check `storage-delete-hides` fails where the configuration of rclone lets such a storage delete for good, as `hard_delete = true` does for Backblaze B2, and `permanent_delete` is not `true`. The output names both settings.

#### Scenario: A delete on Backblaze B2

- GIVEN `delete` is `true` and `permanent_delete` is not set
- WHEN an agent deletes a file
- THEN a listing shows no file, and the user can restore it in the storage service

Verify: `cargo nextest run --test acceptance -E 'test(=storage::delete_hides_where_the_storage_can)'`

### `storage:permissions-cover-a-whole-remote` — The permissions cover a whole remote

The program MUST apply the permissions of a storage service to its whole remote, and reject a project table under it.

#### Scenario: A project table on a storage service

- GIVEN the configuration holds `services.nextcloud.projects."a"`
- WHEN the user runs `agents-bunker doctor config`
- THEN the output says that a storage service has no projects and proposes one remote for each project

Verify: `cargo nextest run --test acceptance -E 'test(=storage::permissions_cover_a_whole_remote)'`

### `storage:write-is-stored-before-the-answer` — A write is stored before the answer

When the gateway answers a write with success, the gateway MUST have the whole file in the storage service.

No readable copy of a stored file stays on the disk of the host. This covers an upload that passes, a download, and a file that waits.

#### Scenario: The storage fails during an upload

- GIVEN the storage service stops in the middle of an upload
- WHEN the client waits for the answer
- THEN the answer is an error, and no copy of the file is left on the host

#### Scenario: A copy in both directions

- GIVEN a file with a known text is in no folder of the host
- WHEN a client sends the file from its memory to the storage, and then gets it back
- THEN both requests pass, and no file on the disk of the host holds the text

Verify: `cargo nextest run --test acceptance -E 'test(=storage::write_is_stored_before_the_answer)'`
