# Services interface contract

The public interface of `SPEC-services.md`.

## Commands and flags

| Command                         | Flag or argument      | Value                                      | Default                                                                                                          | Rule                                       |
| ------------------------------- | --------------------- | ------------------------------------------ | ---------------------------------------------------------------------------------------------------------------- | ------------------------------------------ |
| `agents-bunker service list`    | `[name]`              | a service                                  | every service                                                                                                    | `services:list-names-each-rule`            |
| `agents-bunker service explain` | `<method> <url>`      | a method and an address                    | required                                                                                                         | `services:explain-decides-without-sending` |
| `agents-bunker service explain` | `--body`              | the text of the body, which counts as JSON | empty                                                                                                            | `services:explain-decides-without-sending` |
| `agents-bunker service test`    | `<name>`              | a service                                  | required                                                                                                         | `services:test-sends-one-request`          |
| `agents-bunker service test`    | `--project`           | a project of the service                   | none. Required where `test.path` of the service file holds `{project}`, and a usage error for each other service | `services:test-sends-one-request`          |
| `agents-bunker service command` | `<name> <command...>` | a command of the server                    | required                                                                                                         | `services:server-commands-pass-by-name`    |

## Configuration keys

| Key                                                       | Type              | Default               | Allowed values                                                           | Rule                                        |
| --------------------------------------------------------- | ----------------- | --------------------- | ------------------------------------------------------------------------ | ------------------------------------------- |
| `services.<name>.template`                                | string            | the name of the table | a service file                                                           | `services:service-starts-from-a-template`   |
| `services.<name>.url`                                     | string            | from the service file | an `https://`, `http://`, or `ssh://` address                            | `services:service-values-are-the-users`     |
| `services.<name>.port`                                    | integer           | from the service file | 1024 to 65535, one service each                                          | `gateway:one-local-port-per-service`        |
| `services.<name>.allow.<action>`                          | boolean           | from the service file | the actions below                                                        | `services:each-action-is-a-setting`         |
| `services.<name>.projects."<project>".allow.<action>`     | boolean           | the user level        | the actions below. The name of a project holds no `:`                    | `services:each-action-is-a-setting`         |
| `services.<name>.client_settings`                         | boolean           | `true`                | `true`, `false`                                                          | `services:one-service-sets-the-client`      |
| `services.<name>.push_help`                               | string            | empty                 | one line                                                                 | `gateway:refusal-names-its-reason`          |
| `services.<name>.settings.<key>`                          | string or integer | none                  | a value that the service file asks for                                   | `services:service-values-are-the-users`     |
| `services.<name>.token`, `signing_key`, `rotate`, `key`   | see the contract  | none                  | [token keys](../SPEC-tokens/interface-contract.md#configuration-keys)    | `tokens:secret-has-a-source`                |
| `services.<name>.remote`, `encrypted`, `permanent_delete` | see the contract  | none                  | [storage keys](../SPEC-storage/interface-contract.md#configuration-keys) | `storage:storage-is-a-local-webdav-address` |

### Actions

A service file names its actions, their defaults, and what each one covers. The value `true` allows the action, and `false` refuses it. An action with `listed_only` never passes on a project that the configuration does not list. The program gives a meaning of its own to three names:

| Action   | Meaning in each service                 |
| -------- | --------------------------------------- |
| `read`   | Each read, a clone, and a fetch         |
| `push`   | The transfer of commits to a git server |
| `delete` | Each delete                             |

The actions of the shipped files are in [their contract](../SPEC-shipped-files/interface-contract.md#actions).

## File formats

### `services/<name>.toml`

- Encoding and syntax: UTF-8 TOML, with the common fields of [the catalog](../SPEC-catalog/interface-contract.md#file-formats)
- Rule: `services:service-starts-from-a-template`

| Field               | Type             | Required | Meaning                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| ------------------- | ---------------- | -------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `port`              | integer          | yes      | The default port                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| `url`               | string           | no       | The default address. Without it, the configuration must set one                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `local_host`        | string           | no       | The local address of the service, `127.0.0.2` or `127.0.0.3`. The default is `127.0.0.2`. A service with `client_settings = false` always uses `127.0.0.2`                                                                                                                                                                                                                                                                                                                                                                                    |
| `hosts`             | table of strings | no       | More host names that a client can send on the socket, and for each the start that the gateway puts before the path. The rules and `upstreams` then read the longer path. A file with `hosts` and without `socket = true` is an error of the file, and the message says that `hosts` counts only with a socket                                                                                                                                                                                                                                 |
| `socket`            | boolean          | no       | The gateway also serves a Unix socket, as plain HTTP. The default is `false`                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `follow_redirects`  | boolean          | no       | The gateway follows a redirect to another host. The default is `false`                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `projects`          | boolean          | no       | The service has projects. The default is `true`. Where it is `false`, the program rejects a project table under the service, and the message says that the service has no projects                                                                                                                                                                                                                                                                                                                                                            |
| `upstreams`         | list of tables   | no       | The parts of the service, below. Without it, each request goes to `url`                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `credential.header` | string           | no       | The header that carries the credential                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `credential.form`   | string           | no       | The value of the header, where `{token}` stands for the token, and `{basic:<user>}` for the base64 form of `<user>:<token>`. An example is `Basic {basic:x-access-token}` for git on GitHub, and `Basic {basic:oauth2}` for git on GitLab                                                                                                                                                                                                                                                                                                     |
| `credential.remove` | list of strings  | no       | More headers to remove, from the request of the client and from the answer of the service                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `git.addresses`     | list of strings  | no       | Address starts that git sends to the gateway. `{url}` stands for the address of the service, and `{host}` for its host name                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `commands.<name>`   | string           | no       | A command of an SSH server, and the action that decides it                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `settings`          | list of strings  | no       | Names of the values that the user must give under `settings`, where the service uses `signing_key` or `rotate`                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `settings_optional` | list of strings  | no       | Names of the values that the user can give under `settings`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `credential.renew`  | table            | no       | How the program renews the token, in [the tokens contract](../SPEC-tokens/interface-contract.md#file-formats)                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| `actions.<action>`  | table            | yes      | `{ default, listed_only, covers }`: two booleans and one sentence. All three are required. Each action except `read` is `listed_only` in a service with projects, so `listed_only = false` for such an action is an error of the file. The message names the file, the action, and `listed_only = true` as the way out, or `projects = false` for a service with no projects. In a service with no projects, `listed_only = true` is an error of the file too, and the message says that `listed_only` counts only in a service with projects |
| `rules`             | list of tables   | yes      | [Rules](../SPEC-gateway/interface-contract.md#file-formats)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `session.env`       | table of strings | no       | Variables of a session, where `{gateway_url}` stands for the local address, `{gateway_host}` for its host and port, such as `127.0.0.2:8080`, and `{gateway_socket}` for the path of the socket in the jail                                                                                                                                                                                                                                                                                                                                   |
| `git.config`        | table of strings | no       | Git settings of the session                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `session.files`     | list of tables   | no       | `{ path, content }`, a client file that the jail shows. The names of `session.env` also stand in `content`, and `{settings.<key>}` for a value of the user. A line with a value that the user did not give is left out. In a folder of `session.folders`, the program writes the file new at the start of a session where a top-level key of `content` does not hold its value                                                                                                                                                                |
| `session.folders`   | table of strings | no       | A variable and the name of its folder, such as `GH_CONFIG_DIR = "gh"`. The folder is `$XDG_DATA_HOME/agents-bunker/clients/<service>/<name>`                                                                                                                                                                                                                                                                                                                                                                                                  |
| `test`              | table            | yes      | `{ method, path, status }`, the request of `service test`. `method` needs capitals, as in `methods` of a rule. `path` can hold a query, and `{project}` for the value of `--project`                                                                                                                                                                                                                                                                                                                                                          |

An entry of `upstreams`, by `gateway:one-port-serves-each-part-of-a-service`:

| Field        | Type             | Required | Meaning                                                           |
| ------------ | ---------------- | -------- | ----------------------------------------------------------------- |
| `path`       | string           | yes      | A path pattern                                                    |
| `url`        | string           | no       | The address of this part. The default is the `url` of the service |
| `strip`      | string           | no       | A start of the path that the gateway removes                      |
| `replace`    | table of strings | no       | A whole path, and the path that the service receives for it       |
| `credential` | table            | no       | `header`, `form`, and `remove`, in place of those of the service  |

## Machine output

### `agents-bunker service list --json`

- Stream: stdout
- Format: one JSON object with `services[]`
- Rule: `services:list-names-each-rule`

| Field                    | Type           | Always present | Meaning                                                                                                      |
| ------------------------ | -------------- | -------------- | ------------------------------------------------------------------------------------------------------------ |
| `services[].name`        | string         | yes            | The name of the table                                                                                        |
| `services[].template`    | string         | yes            | The service file                                                                                             |
| `services[].port`        | integer        | yes            | The local port                                                                                               |
| `services[].url`         | string or null | yes            | The address of the service, or null for a storage service                                                    |
| `services[].upstreams[]` | table          | yes            | `{ path, url }`, each part of the service with its address. The list is empty where the service has no parts |
| `services[].remote`      | string or null | yes            | The remote of a storage service, or null for each other one                                                  |
| `services[].rules[]`     | table          | yes            | The fields of a rule                                                                                         |

### `agents-bunker service explain --json`

- Stream: stdout
- Format: one JSON object
- Rule: `services:explain-decides-without-sending`

| Field         | Type           | Always present | Meaning                                                                                                                                                     |
| ------------- | -------------- | -------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `request`     | string         | yes            | The method and the address                                                                                                                                  |
| `service`     | string or null | yes            | The service, or null when no service has the address                                                                                                        |
| `rule`        | table or null  | yes            | The fields of the rule that decided, or null when none matched                                                                                              |
| `project`     | string or null | yes            | The project of the request. Where the path can name more than one, the shortest one that refuses, or the shortest one where each of them allows the request |
| `decision`    | string         | yes            | `allow`, `refuse`, or `none` when no service has the address                                                                                                |
| `action`      | string or null | yes            | The action that decided                                                                                                                                     |
| `setting`     | string or null | yes            | The full key of the setting. Where the refusal of a project decides for a name below it, the key of that project                                            |
| `level`       | string or null | yes            | `default`, `user`, or `project`                                                                                                                             |
| `reason`      | string         | yes            | The reason of the rule                                                                                                                                      |
| `remediation` | string or null | yes            | The line of `config.toml` that changes the decision                                                                                                         |

### `agents-bunker service test --json`

- Stream: stdout
- Format: one JSON object
- Rule: `services:test-sends-one-request`

| Field      | Type            | Always present | Meaning                   |
| ---------- | --------------- | -------------- | ------------------------- |
| `service`  | string          | yes            | The service               |
| `expected` | integer         | yes            | The expected HTTP status  |
| `got`      | integer or null | yes            | The status that came back |
| `result`   | string          | yes            | `pass` or `fail`          |
