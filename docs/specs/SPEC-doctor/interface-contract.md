# Doctor interface contract

The public interface of `SPEC-doctor.md`.

## Commands and flags

| Command                | Flag or argument | Value            | Default                | Rule                                  |
| ---------------------- | ---------------- | ---------------- | ---------------------- | ------------------------------------- |
| `agents-bunker doctor` | `[category]`     | a category below | every category         | `doctor:category-runs-alone`          |
| `agents-bunker doctor` | `--scope`        | `host`, `jail`   | the side where it runs | `doctor:side-is-found-by-itself`      |
| `agents-bunker doctor` | `--strict`       | none             | off                    | `doctor:exit-code-follows-the-result` |

## Checks

A check id is stable. The side says where the check runs.

| Category  | Check                  | Side | Kind | Rule                                           |
| --------- | ---------------------- | ---- | ---- | ---------------------------------------------- |
| `host`    | `system-supported`     | host | hard | `program:linux-with-systemd-only`              |
| `host`    | `setup-complete`       | host | hard | `setup:setup-makes-a-host-ready`               |
| `host`    | `program-place`        | host | note | `setup:update-restarts-the-gateway`            |
| `host`    | `protocols-file`       | host | soft | `doctor:protocols-file-is-checked`             |
| `host`    | `nix-trusted-user`     | host | soft | `doctor:trusted-nix-user-warns`                |
| `config`  | `config-valid`         | both | hard | `doctor:config-check-survives-a-broken-file`   |
| `config`  | `permissions-opened`   | both | note | `doctor:config-shows-the-context`              |
| `config`  | `project-tables`       | host | soft | `doctor:config-shows-the-context`              |
| `config`  | `shipped-file-changed` | both | soft | `catalog:update-keeps-user-files`              |
| `jail`    | `jail-starts`          | host | hard | `doctor:host-can-start-the-jail`               |
| `jail`    | `terminal-injection`   | host | hard | `doctor:host-can-start-the-jail`               |
| `jail`    | `writable-paths`       | host | hard | `jail:missing-path-is-handled-by-its-kind`     |
| `jail`    | `write-patterns`       | host | soft | `doctor:write-patterns-are-counted`            |
| `jail`    | `layout-holds`         | jail | hard | `jail:unlisted-path-is-absent`                 |
| `jail`    | `no-credentials`       | jail | hard | `doctor:jail-shows-no-secret`                  |
| `jail`    | `no-host-sockets`      | jail | hard | `doctor:jail-shows-no-secret`                  |
| `jail`    | `desktop-closed`       | jail | hard | `doctor:desktop-refuses-the-jail`              |
| `network` | `gateway-running`      | host | hard | `gateway:one-local-port-per-service`           |
| `network` | `local-address-only`   | host | hard | `gateway:one-local-port-per-service`           |
| `network` | `services-answer`      | both | hard | `gateway:gateway-answers-its-own-probe`        |
| `network` | `client-settings`      | jail | hard | `services:session-gets-only-enabled-services`  |
| `network` | `permissions-match`    | jail | hard | `doctor:permissions-behave-as-configured`      |
| `tokens`  | `token-present`        | host | hard | `tokens:service-with-no-token-says-so`         |
| `tokens`  | `first-token`          | host | soft | `tokens:service-with-no-token-says-so`         |
| `tokens`  | `token-files-private`  | host | hard | `tokens:token-writes-are-atomic`               |
| `tokens`  | `secret-files-private` | host | hard | `tokens:token-state-is-visible`                |
| `tokens`  | `token-renewal`        | host | hard | `tokens:short-lived-token-is-renewed`          |
| `tokens`  | `token-expiry`         | host | soft | `tokens:token-state-is-visible`                |
| `storage` | `storage-encrypted`    | host | hard | `storage:remote-is-encrypted`                  |
| `storage` | `storage-delete-hides` | host | hard | `storage:delete-hides-where-the-storage-can`   |
| `storage` | `storage-key-backup`   | host | note | `setup:encrypted-storage-warns-about-its-keys` |
| `storage` | `storage-answers`      | both | hard | `storage:storage-is-a-local-webdav-address`    |
| `secrets` | `secret-names`         | host | soft | `doctor:secret-names-in-projects-warn`         |
| `agents`  | `login-visible`        | both | note | `agents:needed-login-is-an-accepted-risk`      |
| `agents`  | `login-source`         | host | note | `tokens:agent-login-has-a-source`              |
| `agents`  | `skills-current`       | host | soft | `skills:skills-match-the-program`              |

`layout-holds` fails where a writable path of the layout is missing, except a login file of the host that an agent file names under `login.files`, where one is read-only, where a folder of `jail.projects` is missing, where a read-only path or a folder of `jail.projects` outside the write set is writable, or where a variable that `jail:host-sockets-are-closed` removes is set. It writes nothing.

`skills-current` warns only about an old skill. Where it finds only a changed skill, a skill with no line, or a list that it cannot read, its status is `pass`, and its message holds what it found. For a skill in a projects folder, `skills:skills-land-for-the-user` gives the way out. `setup-complete` does not fail for a missing skill, or for the files of the update and of the uninstall.

While the configuration holds an error, only these checks run: `config-valid`, `system-supported`, `protocols-file`, `terminal-injection`, `desktop-closed`, and `skills-current`. Each one still runs only on its side and in its category, and `config-valid` runs with each category. `skills-current` then covers only the agents whose command is on the host.

`nix-trusted-user` runs `nix --extra-experimental-features nix-command store info --store daemon --json` and warns only where the field `trusted` says yes. Without `--store daemon`, Nix also says yes for a store that it opens with no daemon. Nix leaves the field out where it does not know the answer. Before Nix 2.19, the command has another name, so the check passes. This comes from the public manual and source of Nix and is not measured, and neither is the form of a yes, `true` or `1`. The manual says: "Adding a user to `trusted-users` is essentially equivalent to giving that user root access to the system."

## Machine output

### `agents-bunker doctor --json`

- Stream: stdout
- Format: one JSON object
- Rule: `doctor:check-names-its-next-step`

| Field                  | Type           | Always present | Meaning                                                                                                        |
| ---------------------- | -------------- | -------------- | -------------------------------------------------------------------------------------------------------------- |
| `scope`                | string         | yes            | `host` or `jail`                                                                                               |
| `status`               | string         | yes            | `pass`, `warn`, or `fail`                                                                                      |
| `skipped[]`            | string         | yes            | The id of each check of the chosen category and side that did not run because the configuration holds an error |
| `checks[].id`          | string         | yes            | The id of the check                                                                                            |
| `checks[].category`    | string         | yes            | The category                                                                                                   |
| `checks[].kind`        | string         | yes            | `hard`, `soft`, or `note`. A note never changes the status                                                     |
| `checks[].status`      | string         | yes            | `pass`, `warn`, or `fail`. A check of the kind `note` always has `pass`, and its message holds what it found   |
| `checks[].message`     | string         | yes            | What the check found, with no secret                                                                           |
| `checks[].remediation` | string or null | yes            | The next step, or null when the check passes                                                                   |

### `agents-bunker doctor config --json`

- Stream: stdout
- Format: the object of `doctor --json`, with the fields `context`, `settings`, and `session_env` of [`config list --json`](../SPEC-config/interface-contract.md#agents-bunker-config-list---json), `problems[]`, and `problems_complete`
- Rule: `doctor:config-shows-the-context`

| Field                | Type            | Always present | Meaning                                                                                                                                                                                                      |
| -------------------- | --------------- | -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `problems[].origin`  | string or null  | yes            | The file that holds the problem, or null where the problem is in no file                                                                                                                                     |
| `problems[].line`    | integer or null | yes            | The line in that file. For a missing key, the line where the innermost table that exists on the path of the key starts. Null where the parser gives none, and for a missing key at the top level of the file |
| `problems[].message` | string          | yes            | What is wrong, with no secret, and with a wrong value only where `config:unknown-key-is-an-error` allows it                                                                                                  |
| `problems[].next`    | string          | yes            | The next step                                                                                                                                                                                                |
| `problems_complete`  | boolean         | yes            | `false` when a file does not parse, a name has no catalog file, or the run left out a check of the configuration, so that more problems can follow after a correction, and `true` in each other case         |

While the configuration holds an error, `settings[]` and `session_env[]` are empty lists. `problems[]` then holds at least one error, so an empty list never means that nothing is set.

`problems[]` holds each error that fails the check `config-valid`, except those that `doctor:config-check-survives-a-broken-file` lets the command leave out, and is empty when the check passes. Where `problems_complete` is `false`, a tool does not take `problems[]` for the complete list. The results of `permissions-opened`, `project-tables`, and `shipped-file-changed` are in `checks[]` only.
