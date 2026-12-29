# Tokens Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`tokens:secret-has-a-source` — A secret comes from a file or a command](#tokenssecret-has-a-source--a-secret-comes-from-a-file-or-a-command)
  - [`tokens:secret-file-is-hidden-in-the-jail` — A secret file is hidden in the jail](#tokenssecret-file-is-hidden-in-the-jail--a-secret-file-is-hidden-in-the-jail)
  - [`tokens:service-with-no-token-says-so` — A service with no token says so](#tokensservice-with-no-token-says-so--a-service-with-no-token-says-so)
  - [`tokens:plain-token-is-used-as-it-is` — A plain token is used as it is](#tokensplain-token-is-used-as-it-is--a-plain-token-is-used-as-it-is)
  - [`tokens:first-token-is-set-once` — The first token is set once](#tokensfirst-token-is-set-once--the-first-token-is-set-once)
  - [`tokens:token-writes-are-atomic` — A token write is atomic and private](#tokenstoken-writes-are-atomic--a-token-write-is-atomic-and-private)
  - [`tokens:credential-is-in-no-process-list` — A credential is in no process list](#tokenscredential-is-in-no-process-list--a-credential-is-in-no-process-list)
  - [`tokens:token-state-is-visible` — The state of each token is visible](#tokenstoken-state-is-visible--the-state-of-each-token-is-visible)
  - [`tokens:short-lived-token-is-renewed` — A short-lived token is renewed](#tokensshort-lived-token-is-renewed--a-short-lived-token-is-renewed)
  - [`tokens:failed-renewal-keeps-the-token` — A failed renewal keeps the token](#tokensfailed-renewal-keeps-the-token--a-failed-renewal-keeps-the-token)

<!--TOC-->

## Purpose

Where the credential of a service comes from, how the program renews it, and how it stores it on the host. How the gateway adds it to a request belongs to `SPEC-gateway.md`. The configuration keys, the files, and the command are in [the interface contract](./SPEC-tokens/interface-contract.md).

## Requirements

### `tokens:secret-has-a-source` — A secret comes from a file or a command

The program MUST read each secret from the source that the configuration names, a `file` or a `command`.

A command that asks for input, or that runs longer than 30 seconds, counts as failed.

The gateway cannot see a new output of a command. After the command fails, or after the service answers 401, it runs the command again for the next request.

#### Scenario: A password manager

- GIVEN `services.jira.token` is `{ command = "pass show jira" }`
- WHEN an agent reads an issue of Jira
- THEN the request passes with the output of that command as the token, without its last line break

#### Scenario: A command gives a new token

- GIVEN the source of a token is a `command`, its output changed, and the service refuses the old token with 401
- WHEN a client sends two allowed requests, one after the other
- THEN the answer to the first is 401, and the second passes with the new token

#### Scenario: A locked password manager

- GIVEN the source of a token is a `command` that fails while the password manager is locked, and a first request got 503
- WHEN the user unlocks the password manager, and the client sends the request again
- THEN the request passes, and the gateway did not restart

Verify: `cargo nextest run --test acceptance -E 'test(=tokens::secret_has_a_source)'`

### `tokens:secret-file-is-hidden-in-the-jail` — A secret file is hidden in the jail

The jail MUST hide each of these files, also inside a folder that another list opens: the file of a secret source, a `key`, the rclone configuration of a storage service, `~/.git-credentials`, `$XDG_CONFIG_HOME/git/credentials`, and each login file that an agent file hides.

The jail never covers the one file in a folder of the host. Where the folder of the file is not private in the jail already, a private read-only folder stands in its place and holds only the other entries. The same holds for the place behind a link. So the file stays hidden when it is created or replaced during the session, where its folder exists at the start.

Where the folder of a secret file does not exist yet, inside a folder that the user opened read-only, a command can read a file that comes there during the session, and the next start hides it. An example is `~/secrets/x/jira` with `~/secrets` open and no `x` in it. The user documentation states this risk, and advises to create the folder before the session, or to keep secret files outside each opened folder. For a login file of git, the text on git below holds in place of this paragraph.

Where the file, or the place behind its link, stands directly in a folder of the host that the session can write, or in a git repository that it can write, the start stops with exit code 78. A session in such a repository could otherwise record the absent file as deleted. The stop also holds when the file does not exist yet, except for a login file of git.

The message names the file, and the folder or the repository, and says to move the file out of the repository where it stands in one, and out of the folder in each other case. For the login of an agent, it names one other way out, which is an agent file that shows the login with its reason. It does not advise to log in first. Where a line that opens paths names the file itself with no wildcard, the start stops with exit code 78 too, and the message says to take that line out of its list. A line with a wildcard that matches the file does not by itself stop the start, and the file stays hidden.

In a read-only folder, an entry that the host adds or replaces during the session does not have to appear in its new state.

Where a link at the git folder, or at a folder above it, leads to a place that the session sees, no private folder stands for it. The link stays a link by `jail:links-stay-links`, and no file is absent there. The whole folder is read-only at its real place, by `jail:read-only-inside-writable`. The user documentation says that a `git checkout` or a `git pull` that changes a file there fails and can stop half way. It names the way out: a linked worktree of that repository has its own copy of these files, so a session edits and commits them there, and the user merges the change outside a session, after a look at the changes of the session. Where that folder is the root of its repository, its `.git` is read-only too, so a session can commit in no worktree of it, and the user changes these files outside a session.

Where `credentials` of git is a link into a folder that the session sees, the start stops with exit code 78, also when the link leads to nothing. The same holds where the git folder is behind such a link and holds `credentials`, and where the user opens a folder with the git folder in it, such as `~/.config`, and `credentials` is a real file there. For `~/.git-credentials`, the same holds where it is such a link, and where the user opens the home folder itself and it is a real file there. The message names the file and the folder where the session would see it, and says `move it out of this folder`. Where a line that opens paths names the file itself with no wildcard, the message names that line too. A link to a place that the session does not see is allowed. A `!` line of `jail.show` for the file does not change this, because a hidden file shows again when the host replaces it.

A missing login file of git never stops the start. A `credentials` or `~/.git-credentials` that is a link to nothing is not missing. A missing `~/.gitconfig` or git folder can still stop the start, by `jail:read-only-inside-writable`. Where the session can write the repository in which the git folder is a real folder, git names each file of that folder that the jail does not show as deleted. The user documentation says that `git status` shows this, that a session can commit it, and that a line of `jail.show` for such a file shows it.

In three cases, a command can read a login file of git that comes later, until the next start stops and names it. In the first case, the git folder is behind a link into a folder that the session sees, also where the link leads to nothing at a place that the session cannot write. In the second case, the user opens a folder above the git folder read-only, such as `~/.config`, and the git folder does not exist. In the third case, the user opens the home folder, read-only or writable, and the file is `~/.git-credentials`. In each other case, a later file is absent in the session.

git creates only `~/.git-credentials` itself. The other file comes when the user names it with `--file`, creates it by hand, or copies it. The user documentation states the three cases as a risk, and advises to keep both files outside each folder that a session sees.

#### Scenario: A secret in an open folder

- GIVEN `jail.show` holds `~/secrets/` and `~/secrets/*`, and a service names the file `~/secrets/jira`
- WHEN a command in the jail reads that file, and reads it again after a program of the host replaced it
- THEN both reads fail

#### Scenario: A file that the host replaces

- GIVEN `~/.config/git` holds `config` and `credentials`
- WHEN a session runs, a program of the host replaces `credentials` with a rename, and a command reads both files
- THEN the read of `credentials` fails, and `config` is readable

#### Scenario: A login of git that the session would see

- GIVEN `~/.config/git/credentials` is a link to a file in `~/Projects/dotfiles`
- WHEN the user runs `agents-bunker run -- true`, again with a `!` line of `jail.show` for the link, and again with a real file in its place and `~/.config/` under `jail.show`. The user then does the same with `~/.git-credentials` and the home folder
- THEN each exit code is 78, and stderr names the file and the folder, and says `move it out of this folder`

#### Scenario: A session in the repository of the git folder

- GIVEN `~/.config/git` is a link to the folder `git` in the repository `~/Projects/dotfiles`, and that folder holds `config` and `work.inc`, both committed
- WHEN the user starts a session in that repository, and a command runs `git status` and reads `~/.config/git/work.inc`
- THEN the output names no change, and the read passes

#### Scenario: The settings in the repository of the git folder

- GIVEN the same link and repository, and `git/ignore` is a link to `ignore-work` in that repository
- WHEN the user starts a session there, and a command writes to `git/config`, to `ignore-work`, and to `git/work.inc`, and creates `git/attributes`
- THEN each write fails

#### Scenario: A login of git that comes later

- GIVEN `~/.config/` is under `jail.show`, and `~/.config/git` holds no `credentials`
- WHEN a session runs, a program of the host creates that file, and a command reads it
- THEN the session starts, and the read fails

#### Scenario: A git folder in a repository that the session writes

- GIVEN `~/.config/` is a git repository under `jail.write`, and `~/.config/git` is a real folder with `work.inc` and `config`, which is a link to a file in a place that no session can write, both committed, and with no `credentials`
- WHEN the user runs `agents-bunker run -- git -C ~/.config status --short`, and then again with `~/.config/git/work.inc` under `jail.show`
- THEN each exit code is 0, the first output names `git/work.inc` as deleted, and the second one does not name it

#### Scenario: A list that names a secret

- GIVEN `jail.show` holds `~/secrets/jira`, and a service names this file as its secret
- WHEN the user runs `agents-bunker run -- true`
- THEN the exit code is 78, and stderr names the file and says to take it out of `jail.show`

#### Scenario: A secret in a writable folder

- GIVEN `jail.write` holds `~/work/`, and a service names the file `~/work/token`
- WHEN the user runs `agents-bunker run -- true`
- THEN the exit code is 78, and stderr names the file and the folder, and says to move the file out of it

#### Scenario: A secret in the home folder

- GIVEN a service names the file `~/token`, and no list opens the home folder or the file
- WHEN a command in the jail reads `~/token`
- THEN the session starts, and the read fails

Verify: `cargo nextest run --test acceptance -E 'test(=tokens::secret_file_is_hidden_in_the_jail)'`

### `tokens:service-with-no-token-says-so` — A service with no token says so

If a service has no usable credential, then the gateway MUST answer 503, say that the service has no token yet, and name the command that sets it.

Where the file of the service has `credential.renew`, and the user gave no secret or no first token yet, the check `first-token` warns and names the next step. `token-present` does not fail for it.

For an SSH key with a passphrase, `services:locked-key-comes-from-the-ssh-agent` states the answer in place of this rule.

#### Scenario: GitLab before its first token

- GIVEN GitLab is enabled with `rotate = true` and has no first token
- WHEN an agent runs `glab issue list`
- THEN the answer names `agents-bunker setup token gitlab`, and the forge received nothing

Verify: `cargo nextest run --test acceptance -E 'test(=tokens::service_with_no_token_says_so)'`

### `tokens:plain-token-is-used-as-it-is` — A plain token is used as it is

Where a service has a `token` and no renewal, the program MUST send that token and never replace it.

#### Scenario: A quick start

- GIVEN `services.github.token` names a file with a personal token
- WHEN an agent reads an issue
- THEN the request passes, and the file is unchanged after a week

Verify: `cargo nextest run --test acceptance -E 'test(=tokens::plain_token_is_used_as_it_is)'`

### `tokens:first-token-is-set-once` — The first token is set once

When the user runs `agents-bunker setup token <service>`, the program MUST read the first token from the terminal with no echo, or from stdin, and store it only when the service has none.

With `--replace`, the program replaces the stored token. The command asks for no other yes, because the token that the user gives is the yes.

The program then rotates the token at once, and makes sure that the new one is in use. Where it is not, the command fails with exit code 69 and names the cause.

#### Scenario: A second run

- GIVEN GitLab has a stored token that the program rotates
- WHEN the user runs `agents-bunker setup token gitlab`
- THEN the exit code is 77, the output names `--replace`, and the stored token is unchanged

#### Scenario: A first token that the service refuses

- GIVEN a made-up service rotates its token, has no stored token, and refuses the one that the user gives
- WHEN the user runs `agents-bunker setup token` for it
- THEN the exit code is 69, and stderr says that the service refused the token

Verify: `cargo nextest run --test acceptance -E 'test(=tokens::first_token_is_set_once)'`

### `tokens:token-writes-are-atomic` — A token write is atomic and private

When the program stores a token, the program MUST replace the file in one step, with mode 0600 in a folder with mode 0700.

#### Scenario: The disk is full

- GIVEN a new token cannot be written to the end
- WHEN the program stores it
- THEN the earlier file is still complete and in use

Verify: `cargo nextest run --test acceptance -E 'test(=tokens::token_writes_are_atomic)'`

### `tokens:credential-is-in-no-process-list` — A credential is in no process list

The program MUST NOT pass a credential as an argument or a variable of a process, and hands it over through a pipe or a file.

#### Scenario: A look at the processes

- GIVEN the program renews a token
- WHEN another process lists the arguments of every process during the renewal
- THEN no part of the key or the token is in the list

Verify: `cargo nextest run --test acceptance -E 'test(=tokens::credential_is_in_no_process_list)'`

### `tokens:token-state-is-visible` — The state of each token is visible

When the user runs `agents-bunker doctor tokens`, the program MUST print the source, the kind, and, where the service gives one, the expiry date of each credential.

It warns when `key_created` is more than 365 days ago.

The check `secret-files-private` fails where the mode of a file that a service names as the `file` of a secret source or as its `key`, or of the configuration of rclone that a storage service uses, lets the group or another user read it. The output names the file and the command that corrects it, `chmod go= <file>`. Where the file is a link, the mode of its target counts. A session starts all the same. The check `token-present` fails where the `file` of a secret source or a `key` is missing or cannot be read.

#### Scenario: A key that is a year old

- GIVEN `services.github.key_created` is 400 days ago
- WHEN the user runs `agents-bunker doctor tokens`
- THEN the line of GitHub says `app`, names the source of the key, and warns about its age

#### Scenario: A secret file that others can read

- GIVEN `services.jira.token` names a file that is a link, and its target has the mode 0640. The configuration of rclone of a storage service has the mode 0644
- WHEN the user runs `agents-bunker doctor tokens`, then `agents-bunker run -- true`, and then the first command again after `chmod go=` on both files
- THEN the first exit code is 78, and the output names both files and `chmod go=`, the second one is 0, and `secret-files-private` passes at the end

Verify: `cargo nextest run --test acceptance -E 'test(=tokens::token_state_is_visible)'`

### `tokens:short-lived-token-is-renewed` — A short-lived token is renewed

Where a service file has a `credential.renew` table and the user gives its secret, the program MUST renew the token at the interval of that table and at the start of the gateway.

At the login of the user, this renewal passes or fails before the gateway opens a port. A failed renewal does not keep the gateway from starting.

#### Scenario: A long session

- GIVEN a service file renews its token every 45 minutes
- WHEN a session sends a request each minute for three hours
- THEN no request fails because a token expired

Verify: `cargo nextest run --test acceptance -E 'test(=tokens::short_lived_token_is_renewed)'`

### `tokens:failed-renewal-keeps-the-token` — A failed renewal keeps the token

If a renewal fails, then the program MUST keep the current token in use and try again before that token expires.

#### Scenario: The service does not answer

- GIVEN a renewal is due, and the service does not answer
- WHEN the renewal runs
- THEN the current token stays in use, and `agents-bunker doctor tokens` warns with its expiry date

Verify: `cargo nextest run --test acceptance -E 'test(=tokens::failed_renewal_keeps_the_token)'`
