# Configuration interface contract

The public interface of `SPEC-config.md`. The `Rule` column of a configuration key names the rule that gives the key its meaning, in the spec of its domain.

## Commands and flags

| Command                                      | Flag or argument | Value                                      | Default            | Rule                                       |
| -------------------------------------------- | ---------------- | ------------------------------------------ | ------------------ | ------------------------------------------ |
| `agents-bunker config list`                  | `[prefix]`       | one or more whole parts of a key           | every key          | `config:list-shows-values-and-sources`     |
| `agents-bunker config get`                   | `<key>`          | a key                                      | required           | `config:get-shows-replaced-values`         |
| `agents-bunker config get`                   | `--all-levels`   | none                                       | off                | `config:get-shows-replaced-values`         |
| `agents-bunker config options`               | `[prefix]`       | one or more whole parts of a key           | every key          | `config:options-lists-every-setting`       |
| `agents-bunker config migrate`               | none             | none                                       | none               | `config:migrate-prints-the-current-format` |
| `config list`, `config get`, `doctor config` | `--project`      | a folder, or a repository name with no `:` | the current folder | `config:context-comes-from-the-folder`     |
| `config list`, `config get`, `doctor config` | `--general`      | none                                       | off                | `config:context-comes-from-the-folder`     |

## File formats

### `config.toml`

- Encoding and syntax: UTF-8 TOML
- Folder: `$XDG_CONFIG_HOME/agents-bunker/`
- Rule: `config:plain-files-on-standard-paths`

```toml
version = 1
tools = ["direnv", "nix", "uv"]

[jail]
projects = ["~/Projects"]
show = ["~/.config/tool/", "!~/.config/tool/secrets/"]
write = ["~/Projects/**/*.ws/"]

[services.github]
template = "github"
token = { command = "pass show github" }

[services.github.allow]
merge = false

[services.github.projects."acme/foo".allow]
push = true

[projects."~/Projects/foo".env]
TEST_SERVER = "http://127.0.0.1:9000"
```

## Configuration keys

A path can start with `~/`, `/`, or an environment variable such as `$XDG_DATA_HOME`. Where `$XDG_CONFIG_HOME`, `$XDG_DATA_HOME`, `$XDG_STATE_HOME`, or `$XDG_CACHE_HOME` is unset or empty, its default counts, which is `~/.config`, `~/.local/share`, `~/.local/state`, or `~/.cache`. This holds in each text of the specs that names one of them. A relative value, or one with a `..` part, in one of the four counts as an error of the configuration, so a command that reads a path below it stops with exit code 78 and names the variable, by `jail:variables-can-name-folders`.

| Key                                       | Type                                                                     | Default                                  | Allowed values                                                                                                                                   | Rule                                        |
| ----------------------------------------- | ------------------------------------------------------------------------ | ---------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------- |
| `version`                                 | integer                                                                  | required                                 | `1`                                                                                                                                              | `config:migrate-prints-the-current-format`  |
| `agents`                                  | list of strings                                                          | `[]`                                     | names of agent files                                                                                                                             | `agents:listed-agents-open-in-each-session` |
| `logins.<agent>`                          | [secret source](../SPEC-tokens/interface-contract.md#configuration-keys) | none                                     | for `<agent>`, the name of an agent file with a login variable, its own or one from `extends`                                                    | `tokens:agent-login-has-a-source`           |
| `tools`                                   | list of strings                                                          | `[]`                                     | names of tool files of the kind `tool`                                                                                                           | `tools:listed-tool-opens-in-each-session`   |
| `jail.*`                                  | table                                                                    | see the contract                         | [jail keys](../SPEC-jail/interface-contract.md#configuration-keys), [write set keys](../SPEC-write-set/interface-contract.md#configuration-keys) | `jail:user-extends-the-layout`              |
| `services.<name>.*`                       | table                                                                    | none                                     | [service keys](../SPEC-services/interface-contract.md#configuration-keys)                                                                        | `services:service-starts-from-a-template`   |
| `projects."<folder>".env`                 | table of strings                                                         | `{}`                                     | variable names and values                                                                                                                        | `jail:configuration-sets-variables`         |
| `projects."<folder>".processes`           | string                                                                   | none                                     | a value of `jail.processes`, which it replaces for this project                                                                                  | `jail:network-and-processes-are-shared`     |
| `projects."<folder>".large_files.tool`    | string                                                                   | none                                     | a tool file of the kind `large-files`                                                                                                            | `tools:large-files-tool-is-per-project`     |
| `projects."<folder>".large_files.storage` | string                                                                   | none                                     | the name of a storage service                                                                                                                    | `tools:large-files-tool-is-per-project`     |
| `doctor.credential_paths`                 | list of paths                                                            | `[]`                                     | paths to add to the list                                                                                                                         | `doctor:jail-shows-no-secret`               |
| `doctor.socket_paths`                     | list of paths                                                            | `[]`                                     | sockets to add to the list                                                                                                                       | `doctor:jail-shows-no-secret`               |
| `doctor.secret_names`                     | list of file patterns                                                    | `[".envrc.local", ".env.local", ".env"]` | file names with `*`                                                                                                                              | `doctor:secret-names-in-projects-warn`      |

## Environment variables

| Variable                                                  | Read when                                                                    | Default when unset                        | Rule                                           |
| --------------------------------------------------------- | ---------------------------------------------------------------------------- | ----------------------------------------- | ---------------------------------------------- |
| `AGENTS_BUNKER_CONFIG_FILE`                               | each command and the gateway start                                           | `config.toml` in the configuration folder | `config:plain-files-on-standard-paths`         |
| `XDG_CONFIG_HOME`                                         | each command and the gateway start                                           | `~/.config`                               | `config:plain-files-on-standard-paths`         |
| `SSH_AUTH_SOCK`                                           | the gateway start                                                            | no ssh-agent                              | `services:locked-key-comes-from-the-ssh-agent` |
| `SSL_CERT_FILE`, one file                                 | the gateway start, and each command that itself sends a request to a service | the authorities of the host               | `answers:untrusted-server-gets-no-request`     |
| `SSL_CERT_DIR`, one or more folders with `:` between them | the gateway start, and each command that itself sends a request to a service | the authorities of the host               | `answers:untrusted-server-gets-no-request`     |

## Output of `config list` and `config get`

Rule: `config:list-shows-values-and-sources`. Each line holds three fields with a tab between them: the level, the origin, and `key=value`.

| Level     | Origin                                                                                            |
| --------- | ------------------------------------------------------------------------------------------------- |
| `project` | The absolute path of the file, then `:` and the line                                              |
| `user`    | The absolute path of the file, then `:` and the line                                              |
| `default` | The catalog file that gives the value, then `:` and the line, or `-` for a default of the program |

```text
default<TAB>services/github:31<TAB>services.github.allow.issues=true
user<TAB>/home/user/.config/agents-bunker/config.toml:14<TAB>services.github.allow.merge=false
project<TAB>/home/user/.config/agents-bunker/config.toml:17<TAB>services.github.allow.push=true
session<TAB>services/github:58<TAB>session.env.GH_TOKEN="dummy"
```

In this example, `<TAB>` stands for one tab. The lines of the settings come first, and then those of the session variables. Both groups are sorted by their key, part by part, and each part in the order of its bytes.

The form of a value:

- A value prints as a TOML value on one line, so a string has its quotes. A setting with no value and no default prints as `<unset>`, with the level `default` and the origin `-`, also with `--all-levels`.
- A table with free names, such as `jail.env`, prints one line for each entry, with the name as the last part of the key. An empty one prints one line with `{}`. `config get` with the key of the table prints the lines of all its entries.
- The configuration holds the source of a secret and never the secret, so the value of a secret source prints like each other value.

The form of an origin:

- A shipped catalog file prints as `<kind>/<name>`, and a catalog file of the user prints as its absolute path.
- Where a file is a link, its path is the path of the link. Where the parser gives no line, the origin of a file is its path alone.

The settings of a project:

- An action of a service prints once, with the key `services.<name>.allow.<action>`. The level `project` says that a project table set it, so the key of that table has no line of its own, and `config get` does not take it.
- The line shows the setting only. An action that needs a listed project is still refused for each other one, by `services:writes-need-a-listed-project`, and `agents-bunker service explain` prints that decision.
- With `--all-levels`, each project table that sets the action has a line, the longest matching name first. A `false` for a project also counts for each name below it, by `services:writes-need-a-listed-project`.
- `jail.processes` prints in the same way, with the level `project` where `projects."<folder>".processes` set it.
- `projects."<folder>".large_files.*` and `projects."<folder>".env` print with their full key, only in the context of that project, and only where the configuration holds them. The folder prints as the configuration writes it, and `config get` takes it in that form.

The variables of a session:

- `config list` prints one line with the word `session` in place of the level and the key `session.env.<NAME>` for each variable that the configuration, a tool file, or a service file gives to a session of the context. `config get` and a prefix take these keys too, and `config options` does not list them.
- The value is the one that the session gets, with each placeholder filled in. The origin is that of the setting or the catalog file that won. Where two catalog files give the same value, the first one in the order of `<kind>/<name>` wins. `--all-levels` prints one line for each setting and each catalog file that gives the variable: first the project level, then the user level, then the catalog files in the order of `<kind>/<name>`.
- The variables of an agent file depend on the command of `agents-bunker run`, so they are not in the output. `agents-bunker catalog view` shows them.

## Output of `config options`

Rule: `config:options-lists-every-setting`. Each line holds five fields with a tab between them: the key, the type, the accepted values, the default, and the meaning. An empty field prints as `-`.

The lines are in the order of `config list`. A free part prints as the tables of the configuration keys name it, such as `<name>` or `<action>`, and an argument can hold a real name in its place, so `services.github.port` selects `services.<name>.port`. In the same way, the key of an entry selects its table, so `jail.env.FOO` selects `jail.env`.

A default that is no fixed value prints as `-`, and the meaning says what gives it: a catalog file, another key, the name of the table, or another program. `config get` prints the value of each key that it takes.

## Prefixes

For `config list` and `config options`, a prefix is one or more whole parts of a key. `jail` selects each key under `jail`, `jai` selects none, and a full key selects that key only. For `config options`, a prefix that fits no available setting is a usage error. For `config list`, a prefix that fits no available setting and no `session.env` key of the context is one. Both errors name `agents-bunker config options`. In `config list`, a prefix that fits a setting with no line in the context prints nothing and exits with 0. `session.env` is a valid prefix of `config list`, also in a session with no variable, and never one of `config options`.

## Machine output

### `agents-bunker config list --json`

- Stream: stdout
- Format: one JSON object
- Rule: `config:list-shows-values-and-sources`

```json
{ "schema_version": 1, "context": { "project": "/home/user/Projects/foo", "repository": "acme/foo", "service": "github" }, "settings": [{ "key": "services.github.allow.push", "value": true, "secret": false, "level": "project", "origin": "/home/user/.config/agents-bunker/config.toml", "line": 17 }] }
```

| Field                  | Type            | Always present | Meaning                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| ---------------------- | --------------- | -------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `context.project`      | string or null  | yes            | The absolute path of the main checkout, also for a linked worktree that its entry in the git folder names back. For a submodule and a linked worktree of it, `core.worktree` in its git folder names the main checkout. For a bare repository and a linked worktree of it, the path of the bare repository. A separate git folder names no main checkout, so each checkout of such a repository is its own project, a linked worktree included. The same holds for a checkout whose git folder does not name it back. Outside a git repository, and where git cannot read the repository, the folder itself. Null for `--general` and for a repository that `--project` names |
| `context.repository`   | string or null  | yes            | The path of the address of `origin` without `.git`, or the name that `--project` gives. Null for `--general` and where there is none                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `context.service`      | string or null  | yes            | The enabled service that has the address of `origin`, or null for `--general`, for a name that `--project` gives, and where there is none                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| `settings[]`           | table           | yes            | One object for each setting line of the plain output, in the same order                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| `settings[].key`       | string          | yes            | The full key                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `settings[].value`     | any             | yes            | The value, or null for a setting with no value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| `settings[].secret`    | boolean         | yes            | `false` for each setting, because the configuration holds no secret                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `settings[].level`     | string          | yes            | `default`, `user`, or `project`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `settings[].origin`    | string or null  | yes            | The origin of the plain output without the line, or null for a default of the program and for a setting with no value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `settings[].line`      | integer or null | yes            | The line in that file, or null where the origin has none                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `session_env[]`        | table           | yes            | One object for each session variable of the plain output, in the same order                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `session_env[].key`    | string          | yes            | `session.env.<NAME>`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `session_env[].value`  | string          | yes            | The value that the session gets                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `session_env[].origin` | string or null  | yes            | As in `settings[]`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `session_env[].line`   | integer or null | yes            | As in `settings[]`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |

`config get --json` prints the same object with the lines of the asked key only, so `settings` or `session_env` can be an empty list. With `--all-levels`, `settings` or `session_env` holds one object for each line, in the order of the plain output.

### `agents-bunker config options --json`

- Stream: stdout
- Format: one JSON object with `options[]`
- Rule: `config:options-lists-every-setting`

| Field                   | Type                  | Always present | Meaning                                                                                                                    |
| ----------------------- | --------------------- | -------------- | -------------------------------------------------------------------------------------------------------------------------- |
| `options[].key`         | string                | yes            | The full key, with each free part as in the plain output                                                                   |
| `options[].type`        | string                | yes            | The type of the value                                                                                                      |
| `options[].accepted`    | list, string, or null | yes            | The list of the accepted values, one text for a range or a form such as `1024 to 65535`, or null for any value of the type |
| `options[].default`     | any                   | yes            | The default, or null when the key has none or the default is no fixed value                                                |
| `options[].description` | string                | yes            | The meaning, in one sentence                                                                                               |
| `options[].secret`      | boolean               | yes            | `false` for each setting, because the configuration holds no secret                                                        |
