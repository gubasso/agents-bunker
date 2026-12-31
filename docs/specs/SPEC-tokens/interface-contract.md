# Tokens interface contract

The public interface of `SPEC-tokens.md`.

## Commands and flags

| Command                     | Flag or argument | Value     | Default  | Rule                             |
| --------------------------- | ---------------- | --------- | -------- | -------------------------------- |
| `agents-bunker setup token` | `<service>`      | a service | required | `tokens:first-token-is-set-once` |
| `agents-bunker setup token` | `--replace`      | none      | off      | `tokens:first-token-is-set-once` |

## File formats

### `$XDG_STATE_HOME/agents-bunker/tokens/<service>`

- Encoding and syntax: private to the program, mode 0600
- Rule: `tokens:token-writes-are-atomic`

### The table `credential.renew` of a service file

- Encoding and syntax: a TOML table
- Rule: `tokens:short-lived-token-is-renewed`

| Field          | Type   | Required | Meaning                                                                                                                             |
| -------------- | ------ | -------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| `method`       | string | yes      | `signed-exchange` signs a request with the key of the user and gets a token. `rotate` sends the current token and gets the next one |
| `url`          | string | yes      | The address of the request, where `{settings.<key>}` stands for a value of the user                                                 |
| `every`        | string | yes      | The interval, such as `45m` or `7d`                                                                                                 |
| `lifetime`     | string | no       | The lifetime to ask for, such as `14d`                                                                                              |
| `issuer`       | string | no       | The issuer of the signed request                                                                                                    |
| `token_field`  | string | yes      | The field of the answer that holds the token                                                                                        |
| `expiry_field` | string | no       | The field of the answer that holds the expiry date                                                                                  |

## Machine output

### The cause in the answer 503

- Stream: the body of the HTTP answer, as a part of the message
- Rule: `tokens:service-with-no-token-says-so`

Where more than one cause fits, the first one in this table counts. So a renewal that fails because its key has no source that works names the source.

| Cause                                                                           | Sentence                                              |
| ------------------------------------------------------------------------------- | ----------------------------------------------------- |
| The command fails, asks for input, or runs longer than 30 seconds               | `the command failed or asked for input`               |
| The command prints more than 64 KiB                                             | `the output of the command is longer than 64 KiB`     |
| The path of the `file` has a variable that is unset or empty and has no default | `the path of the file has an unset or empty variable` |
| The `file` or the `key` is missing                                              | `the file is missing`                                 |
| The `file` or the `key` cannot be read                                          | `the file cannot be read`                             |
| The first line is longer than 8 KiB                                             | `the first line is longer than 8 KiB`                 |
| The first line is empty                                                         | `the first line is empty`                             |
| The program cannot read its own stored token                                    | `the stored token cannot be read`                     |
| The renewal failed, and the service has no token that is still valid            | `the renewal of the token failed`                     |

## Configuration keys

A secret source is a table with one of two keys: `file`, a path, or `command`, a string that `sh -c` runs. The first line of the result is the secret, except for a private key, which is the whole result.

| Key                           | Type          | Default | Allowed values                                                                                | Rule                                       |
| ----------------------------- | ------------- | ------- | --------------------------------------------------------------------------------------------- | ------------------------------------------ |
| `services.<name>.token`       | secret source | none    | `{ file }` or `{ command }`                                                                   | `tokens:plain-token-is-used-as-it-is`      |
| `services.<name>.signing_key` | secret source | none    | for a service file with the method `signed-exchange`                                          | `tokens:short-lived-token-is-renewed`      |
| `services.<name>.key_created` | date          | none    | the day when the user made the `signing_key`                                                  | `tokens:token-state-is-visible`            |
| `services.<name>.rotate`      | boolean       | `false` | for a service file with the method `rotate`. The first token comes from `setup token`         | `tokens:short-lived-token-is-renewed`      |
| `services.<name>.key`         | path          | none    | an SSH private key, for an `ssh://` address. A key with a passphrase comes from the ssh-agent | `services:git-servers-over-ssh-are-served` |

A service has exactly one of `token`, `signing_key`, `rotate`, and `key`. The program rejects a configuration with two of them.
