# Tokens Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`tokens:secret-has-a-source` — A secret comes from a file or a command](#tokenssecret-has-a-source--a-secret-comes-from-a-file-or-a-command)
  - [`tokens:agent-login-has-a-source` — A login token of an agent can come from a secret source](#tokensagent-login-has-a-source--a-login-token-of-an-agent-can-come-from-a-secret-source)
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

Where the credential of a service and the login token of an agent come from, how the program renews a credential, and how it stores it on the host. How the gateway adds it to a request belongs to `SPEC-gateway.md`. The configuration keys, the files, and the command are in [the interface contract](./SPEC-tokens/interface-contract.md).

## Requirements

### `tokens:secret-has-a-source` — A secret comes from a file or a command

The program MUST read each secret from the source that the configuration names, a `file` or a `command`.

A command that asks for input, or that runs longer than 30 seconds, counts as failed. The program ends the command at this limit, with each process of its process group. The limit also holds after the end of the program that started the command, also after SIGKILL. So the command can go on for the rest of its 30 seconds, but no longer. Each command runs in the folder `/`, by `jail:configuration-sets-variables`, and a message that names a failed command also names that folder. The user documentation says that a relative path in the command does not work, and names the limit of 64 KiB. Where the secret is the first line, a source with an empty one, or with one longer than 8 KiB, counts as failed too. So does a command that prints more than 64 KiB to its standard output, and the message names this cause. The program does not end it earlier for this. A `file` with a variable that is unset or empty and has no default counts as a missing file, and a message that names the file also names the variable. Where systemd runs the gateway, the command for a service does not get a variable that only a shell sets. The user documentation says so. The gateway cannot see a new output of a command. After the command fails, or after the service answers 401, it runs the command again for the next request.

#### Scenario: A password manager

- GIVEN `services.jira.token` is `{ command = "pass show jira" }`
- WHEN an agent reads an issue of Jira
- THEN the request passes with the output of that command as the token, without its last line break

#### Scenario: A command gives a new token

- GIVEN the source of a token is a `command`, its output changed, and the service refuses the old token with 401
- WHEN a client sends two allowed requests, one after the other
- THEN the answer to the first is 401, and the second passes with the new token

#### Scenario: A locked password manager

- GIVEN the source of a token is a `command` that starts a script. While the password manager is locked, the script writes `made-up-1` to stdout and `made-up-2` to stderr, and fails. A second service names a `file` that is missing
- WHEN a client sends two requests to each service, the user unlocks the password manager and creates the file, and the client sends one more request to each
- THEN each of the first four answers is 503, names the service, and says `the command failed or asked for input` or `the file is missing`. None of them holds the command, the path of the file, `made-up-1`, or `made-up-2`, or says that the service has no token yet. The log has one new line for each service, with the command and the folder `/`, or with the file, and holds neither made-up text. The last two requests pass, and the gateway did not restart

Verify: `cargo nextest run --test acceptance -E 'test(=tokens::secret_has_a_source)'`

### `tokens:agent-login-has-a-source` — A login token of an agent can come from a secret source

Where `logins.<agent>` names a secret source, `agents-bunker run` MUST read it outside the jail at each start of that agent, and hand over only the token, in the way of `agents:token-variable-is-handed-over`.

The key counts only for the agent file with that name, and never for one of another name that extends it. Where more than one gives a value, `env` counts before the caller, and the caller before `logins`. Where one of the first two counts, the program neither reads the source nor checks its owner and mode. The file stays hidden by `tokens:secret-file-is-hidden-in-the-jail`. A start inside the jail reads no source. The program reads the source, with the checks of its file, after the checks of the configuration and the catalog files that need no look at a place that a session can write, such as a folder, a link, or a hidden file. It looks at each such place after the reading, also at the place of the source file that the jail hides, and then creates the first file. So the wait for the source makes no such answer old. The one exception is the project of the start folder, because its `env` can hold the token. The program finds it before the reading, and the values of this project in the configuration count for the session, also where the folder changes during the reading. What the session can write is found after the reading, as each other place.

Where another user owns the `file`, or where its mode lets the group or another user read or write it, the start stops with exit code 78. stderr says that the agent does not start, and names the file and the correction. For the mode, it is `chmod go= <file>`. For another owner, such as root, stderr names the owner, `root` by its name and each other one by its number, and says to make the user the owner in the tool that writes the file, or to name another file. Where the file is a link, only the owner and the mode of its target count.

Where the file is missing or cannot be read, the command fails, or the first line is empty or too long, the start stops with exit code 70. stderr says that the agent does not start, and names the key, the `file` or the `command`, and the cause, such as the exit code of the command, the signal that ended it, or an empty output. For a missing file, it also names the text of `login.token_step`, and `agents-bunker setup` prints an open step with both.

The command gets the variables of the caller, because a password manager needs some of them, such as the address of its agent. The user documentation says so. Where stdin and stderr of the start are a terminal, the command gets both. So it can ask there, Ctrl+C ends it and the start, also where it prints without end, and its error output shows at once and not a second time. No time limit ends it, also not after the end of the start. The folder `/`, the 8 KiB, and the 64 KiB of `tokens:secret-has-a-source` hold in each case. Where one of the two is no terminal, its limits on a question and on the time hold too, and the message on a failed command shows its error output unchanged, which the program keeps only in memory. The standard output can hold the token, so the program shows no part of it and writes it to no file and no log. Where a failed command wrote to it, the message says that there was output, and that it is withheld because it can hold the token. It names no part and no length of it, and says to run the command in a terminal of the host to see it. The user documentation says that where stdin or stderr is no terminal, such as in `cat notes | agents-bunker run -- claude -p`, a locked password manager possibly cannot ask, and has only 30 seconds, so the user unlocks it first.

The check `login-source` of `agents-bunker doctor agents` covers each agent file with a login variable whose command is on the host. It names what the next start uses: a value under `env`, the variable of the caller, the key, the login in the folder of the sessions, or none of these. Where the token of another agent hides that login, it says so and names that agent. For none, it names the key to set and that text. Where a login file of the agent file belongs in a folder of the sessions, it first names a login in a session as the default way, except where such a token hides it. It runs no command, and says so for a key with a `command`.

#### Scenario: One login for one agent file

- GIVEN the agent file `foo` names a login variable, `bar` extends `foo` with a command of its own, and `logins.foo` names a command that prints `one` and a second line
- WHEN the user starts `foo` with the variable unset, empty, and set to `two`, and then starts `bar`
- THEN `foo` gets `one`, `one`, and `two` through the pipe, `bar` gets no token, and no environment in the jail holds a token

#### Scenario: A login file that others can read

- GIVEN `logins.foo` names a link to a private file of the user
- WHEN the user starts `foo`, starts it again after `chmod g+r` on the target, and again with a link to a file of root
- THEN the first session gets the token. The other two exit codes are 78, and no agent starts. stderr names the file each time, first with `chmod go=`, and then with root as the owner and both ways out

#### Scenario: A login source that gives nothing

- GIVEN `logins.foo` names a missing file, then a command that prints `one`, writes `locked` to stderr, and ends with 3, and then a command that prints nothing and ends with 0. After these come the file `$FOO_DIR/token` with the variable unset, a file with a first line of 9000 characters, a command that prints 100 KiB in short lines and ends with 0, and the command `cat token`, where the script starts `foo` in a folder that holds a file `token`
- WHEN a script with no terminal starts `foo` each time, and runs `agents-bunker setup --check` and `agents-bunker doctor` with the missing file
- THEN each start ends with 70, and no agent starts. stderr names `logins.foo` each time, with the file, with the command, 3, and `locked`, with the command and the empty output, with `FOO_DIR`, with a first line that is too long, with an output that is too long, or with `cat token`, its exit code, and the folder `/`. For the second one, stderr also says that an output is withheld. No output holds `one`. `setup --check` names the file and the text of `login.token_step`, and `token-present` fails

#### Scenario: A password manager that asks

- GIVEN `logins.foo` names a command that writes `PIN?` to stderr, reads one line from stdin, and prints `one` for the line `1234` and fails for each other one
- WHEN the user starts `foo` in a terminal and types `1234` after 35 seconds, and then a script starts it with no terminal. The user then adds an unknown key to `config.toml` and starts `foo` in the terminal again
- THEN the terminal shows `PIN?` one time, and `foo` gets `one`. The second exit code is 70, and stderr holds `PIN?`. The third one is 78, and the terminal shows no new `PIN?`

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=tokens::agent_login_has_a_source) | test(=tokens::missing_login_file_is_an_open_step) | test(=tokens::next_login_of_an_agent_is_named) | test(=tokens::login_file_of_others_stops_the_start) | test(=tokens::login_source_that_gives_nothing_stops_the_start) | test(=tokens::password_manager_asks_only_in_a_terminal)'`

### `tokens:secret-file-is-hidden-in-the-jail` — A secret file is hidden in the jail

The jail MUST hide each of these files at the place that it has at the start of the session, also inside a folder that another list opens: the file of a secret source, a `key`, the rclone configuration of a storage service, `~/.git-credentials`, `$XDG_CONFIG_HOME/git/credentials`, and each login file that an agent file hides, in use or not, by `agents:login-is-hidden-where-possible`.

The jail never covers the one file in a folder of the host. Where the folder of the file is not private in the jail already, a private read-only folder stands in its place and holds only the other entries. The same holds for the place to which a link leads at the start of the session. So a file that is created or replaced at one of these places during the session stays hidden, where its folder exists at the start. Where the host points the link, or a link on the way, to a new place during the session, the new file stays hidden in the same folder. In another folder that the session sees, a command can read it until the next start. An earlier version that nothing names any more is no secret file, so a later session can read it where a list opens its folder. The user documentation states both risks. On links to a secret, the user documentation begins with two sentences: `Name the real place of a secret.` and `Open no folder that holds one.` These cases follow. Where the user needs a folder above the versions of a secret open, each folder that holds a version, also an earlier one, needs its own `!` line of `jail.show`. The line stands below the line that opens the folder above, and names the real folder and never a link. A leaked secret must become invalid at its service, because a new link alone does not do that. A link on the way to a secret that stands in a project, such as a dotfiles repository, or beside one stops each session in each project. A line of `write` with a wildcard behind a folder counts for the whole folder above the wildcard, and a line with no folder in front, such as `target/` or `*.log`, counts for each folder that matches it. This covers the folders above the home folder too, so `home/` counts for each link in it. The program does not look at what the line matched for an earlier session. With `~/*.log`, a link such as `~/.config` or `~/.claude` on the way to a secret then stops each start. The way out is to name the real place of the secret, or to write the line with a folder in front of the wildcard, such as `~/logs/*.log`. That line does not open what `~/*.log` opened, so the user moves the files too. A `!` line makes the counted folder no smaller. A place that does not count for this stop is outside each project, each folder that a line of `write` opens or counts for, and each folder of the sessions. Where the user did not make the link, a session possibly made it. The user then ends the open sessions, looks where the link leads, removes it, and does not write its target as the real place. Until the user has corrected the path and ended the open sessions, a session can turn a link on the way to a secret, or put a real folder in its place. In the second case, no message comes. A session can also turn the link to an empty place. For the login of an agent, the next starts then find no file and go on with no message, and the login stays readable at its real place. The user documentation says: correct the path, look where the login file stands now, then end the open sessions. It names the sign, a service or an agent that gets a wrong login, and the way out, the real place of the secret outside each folder that a session can write. Where a list opens the folder of a secret file, each other entry in it takes room in the start: 2000 other files fit, and with 3500 the start stops with exit code 78, by `jail:user-extends-the-layout`. The message does not name this folder. The user documentation says to keep a secret file in a folder with few other files.

Where the folder of a secret file does not exist yet, inside a folder that the user opened read-only, a command can read a file that comes there during the session, and the next start hides it. An example is `~/secrets/x/jira` with `~/secrets` open and no `x` in it. The user documentation states this risk, and advises to create the folder before the session, or to keep secret files outside each opened folder. For a login file of git, the text on git below holds in place of this paragraph.

Where the file, or the place behind its link, stands directly in a folder of the host that the session can write, or in a git repository that it can write, the start stops with exit code 78. A session in such a repository could otherwise record the absent file as deleted. The stop also holds when the file does not exist yet, except for a login file of git or of an agent. A missing login file of an agent stops no start, for each agent and each command. It is missing only where nothing stands at its path. A link to nothing, a folder, or a pipe there counts as an existing file, because a session can put one there and wait for the login of the host. So it stops the start only where a login file that exists would stop it too, in a place that a session can write. In each other place, it stops nothing. A login file in a folder that the session hides under `hidden_folders` stops no start because a line opens a place around it for writing. Where that folder stands in a git repository that the session can write, the start stops, and the message says to move the login file out of it. For a folder under `hidden_folders`, the session can write a repository only where it can write its git folder. The start can also stop where a line closes the git folder of that repository. An example is `!~/.foo/.git/` under `jail.write`. The stop for a link on the way to it stays. Where the file is missing in a folder or a repository that the session can write, no private folder stands for it. So where the user logs in on the host while such a session runs, the session can read the new login until it ends, for each agent, in use or not, except in a folder under `hidden_folders`, because each session hides that folder. The next start there stops and names the file. The message names the file, and the folder or the repository, and says to move the file out of the repository where it stands in one, and out of the folder in each other case. Where the file itself is a link there, the message is that of `jail:read-only-inside-writable` for such a link in place of this one. For a login file that an agent file hides, where that agent file has `login.token_env`, it names a second way out: to use a login token and delete the login file. Where a line of `jail.write` names the folder of a login file that its agent file shows with a reason, the message names one more way out: to take that line out of `jail.write` and put it into the agent file of the user for that agent. Where only a shipped file has the name, the message names an own file that extends it, for example `write = ["$CODEX_HOME/"]` in `agents/codex.toml` with `extends = "codex"`. Both messages use the names of the agent at hand. In a repository, the first way says to move the login file out of the repository, for example with a real folder at the place of the link, and to link only the other files in it. The message does not advise to log in first. Where a line that opens paths names, with no wildcard, the file itself or a path that leads to the same place, the start stops with exit code 78 too. The message names the file and the path as the line gives it, and says to take that line out of its list. A line with a wildcard that matches one of them does not by itself stop the start, except for a link on the way to a secret, by `jail:read-only-inside-writable`, and the file stays hidden. Where another stop of this rule applies too, either message is right, but for a login file of git, the text on git below holds. In a read-only folder, an entry that the host adds or replaces during the session does not have to appear in its new state.

Where a link at the git folder, or at a folder above it, leads to a place that the session sees, no private folder stands for it. The link stays a link by `jail:links-stay-links`, and no file is absent there. The whole folder is read-only at its real place, by `jail:read-only-inside-writable`. The user documentation says that a `git checkout` or a `git pull` that changes a file there fails and can stop half way. It names the way out: a linked worktree of that repository has its own copy of these files, so a session edits and commits them there, and the user merges the change outside a session, after a look at the changes of the session. Where that folder is the root of its repository, its `.git` is read-only too, so a session can commit in no worktree of it, and the user changes these files outside a session. Where `credentials` of git is a link into a folder that the session sees, the start stops with exit code 78, also when the link leads to nothing. The same holds where the git folder is behind such a link and holds `credentials`, and where the user opens a folder with the git folder in it, such as `~/.config`, and `credentials` is a real file there. For `~/.git-credentials`, the same holds where it is such a link, and where the user opens the home folder itself and it is a real file there. The message names the file and the folder where the session would see it, and says `move it out of this folder`. Where a line that opens paths names the file itself with no wildcard, the message names that line too. A link to a place that the session does not see is allowed. A `!` line of `jail.show` for the file does not change this, because a hidden file shows again when the host replaces it.

A missing login file of git never stops the start. A `credentials` or `~/.git-credentials` that is a link to nothing is not missing. A missing `~/.gitconfig` or git folder can still stop the start, by `jail:read-only-inside-writable`. Where the session can write the repository in which the git folder is a real folder, git names each file of that folder that the jail does not show as deleted. The user documentation says that `git status` shows this, that a session can commit it, and that a line of `jail.show` for such a file shows it. Apart from a link that the host points to a new place, a command can read a login file of git that comes later in three cases, until the next start stops and names it. In the first case, the git folder is behind a link into a folder that the session sees, also where the link leads to nothing at a place that the session cannot write. In the second case, the user opens a folder above the git folder read-only, such as `~/.config`, and the git folder does not exist. In the third case, the user opens the home folder, read-only or writable, and the file is `~/.git-credentials`. In each other case, apart from such a link, a later file is absent in the session. git creates only `~/.git-credentials` itself. The other file comes when the user names it with `--file`, creates it by hand, or copies it. The user documentation states the three cases as a risk, and advises to keep both files outside each folder that a session sees.

#### Scenario: A secret in an open folder

- GIVEN `jail.show` holds `~/secrets/` and `~/secrets/*`, a service names the file `~/secrets/jira`, and one with an `ssh://` address has the `key` `~/secrets/key`
- WHEN a command in the jail reads both files, and reads them again after a program of the host replaced them
- THEN each read fails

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

- GIVEN `jail.show` holds `~/secrets/jira`, and a service names this file as its secret. In a second configuration, the service names `~/jira`, a link to `~/link`, which is a link to `~/secrets/jira`. The third one is like the second one, but only `jail.write` holds a line, `~/link`
- WHEN the user runs `agents-bunker run -- true` with each configuration
- THEN each exit code is 78, and stderr says to take the line out of its list. It names the secret file as the service gives it, and the path of the line, which is `~/link` the third time and `~/secrets/jira` before

#### Scenario: A secret in a writable folder

- GIVEN `jail.write` holds `~/work/`, and a service names the file `~/work/token`
- WHEN the user runs `agents-bunker run -- true`, again with a link to `~/secrets/token` in its place, and again with `~/secrets/token` in the service
- THEN the first exit code is 78, and stderr names the file and the folder, and says to move the file out of it. The second one is 78, and stderr names the link and `~/secrets/token`, and both ways out. The third one is 0

#### Scenario: A link that a session can change

- GIVEN `jail.write` holds `~/.tool/`, and `jail.show` opens `~/secrets/`, which holds `jira`, `rclone.conf`, and `login`. `~/.tool/a/s` and `~/s` are links to `~/secrets`, and `~/t` is a link to `~/.tool/a/s/jira`. In four configurations, a service names `~/.tool/a/s/jira`, a service names `~/t`, `rclone_config` names `~/.tool/a/s/rclone.conf`, and an agent file that `agents` lists hides the login file `~/.tool/a/s/login`. In two more, a service names `~/s/jira`, and that agent file hides `~/s/login`
- WHEN the user runs `agents-bunker run -- true` with each configuration, and in each session that starts, a command reads the file in `~/secrets`
- THEN the first four exit codes are 78. stderr names the path, the link, and the real place, and both ways out, and says to make sure first that the link leads to the right place. The last two sessions start with no message about the link, and the reads fail

#### Scenario: A link that a line of `write` with a wildcard covers

- GIVEN `jail.show` holds `~/`. `~/s`, `~/x/a.log/s`, `~/x/target/s`, `~/x/logs/s`, and `~/x/other/s` are links to `~/secrets`, which holds `jira`. `jail.write` holds one line, and a service names `jira` through one link
- WHEN the user runs `agents-bunker run -- true` with `*.log` and `~/x/a.log/s`, with `target/` and `~/x/target/s`, with `**/logs/` and `~/x/logs/s`, and with `~/*.log`, which matches nothing, and `~/s`. The user then runs it with `*.log` and `~/s`, with `target/` and `~/x/other/s`, and with `~/logs/*.log` and `~/s`
- THEN the first four exit codes are 78, and stderr names the link and both ways out, and says how a line with a wildcard counts. The last three sessions start with no message about the link

#### Scenario: A link that a session of another project can change

- GIVEN `~/.foo` is a link to `~/Projects/dotfiles/foo`, a folder in the repository `~/Projects/dotfiles`. It holds the files `jira` and `login`, and the link `s` to `~/secrets`. `~/secrets` and `~/other`, which `jail.show` opens, hold files with these names too. `~/Projects/bar` is another repository, and no line of `jail.write` opens the home folder or has a wildcard directly in it. In the first configuration, a service names `~/.foo/jira`. In the second one, a service names `~/.foo/s/jira`. In the third one, no service names a file, and an agent file hides `~/.foo/s/login`
- WHEN with the first configuration, the user starts a session in `bar`, which reads the file, and then one in `dotfiles`. For the second one, a session in `dotfiles` points `s` to `~/other` before the user names the secret. For the third one, `s` leads to `~/secrets` again, and a session in `dotfiles` does the same before the agent file names the login. Each time, the user then starts a plain command in `bar`
- THEN the first session starts with no message about the link, and the read fails. The second exit code is 78, and stderr names the file and the repository. Each start in `bar` after the change of `s` has the exit code 78, and stderr names `s` and the place in `~/other`, and says to make sure first that the link leads to the right place

#### Scenario: A link in a folder of another agent

- GIVEN the agent file `foo`, which is not in use, has `FOO_HOME = "data"` under `session.folders`. `jail.show` opens `~/secrets/`, which holds `jira`. `clients/foo/data/s` is a link to `~/secrets`
- WHEN the user runs `agents-bunker run -- true` with a service that names `jira` through that link
- THEN the exit code is 78, and stderr names the link and its real place

#### Scenario: A login in a hidden folder

- GIVEN `jail.write` holds `~/.foo/`, and an agent file that is not in use names `~/.foo/state` under `hidden_folders` and the login file `~/.foo/state/login`, which exists
- WHEN the user runs `agents-bunker run -- true`, and then again in a repository that holds the real folder behind the link `~/.foo/state`, with no line in `jail.write`. The third start is like the first one, but the home folder is itself a git repository
- THEN the first and the third exit code are 0. The second one is 78, and stderr names the login file

#### Scenario: A secret in the home folder

- GIVEN a service names the file `~/token`, and no list opens the home folder or the file
- WHEN a command in the jail reads `~/token`
- THEN the session starts, and the read fails

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=tokens::secret_file_is_hidden_in_the_jail) | test(=jail::git_settings_in_the_repository_of_the_session_stay) | test(=tokens::line_with_a_wildcard_opens_no_secret) | test(=tokens::list_that_names_a_secret_stops_the_start) | test(=tokens::login_of_git_is_absent_or_stops_the_start) | test(=tokens::secret_behind_a_link_that_a_session_can_change_stops_the_start) | test(=tokens::secret_behind_a_link_that_stays_is_hidden_at_its_real_place)'`

### `tokens:service-with-no-token-says-so` — A service with no token says so

If a service has no usable credential, then the gateway MUST answer 503 and name the service and the cause. Where the service has no source of a secret and no stored token, the answer says that it has no token yet, and names the command that sets it. In each other case, it gives the cause as a plain sentence of [the interface contract](./SPEC-tokens/interface-contract.md#the-cause-in-the-answer-503). The answer then holds no path, no name of a variable, no text of a command, and nothing of its output, because a session reads it. The log also names the service and the cause, with the file, or with the command and its folder. It holds nothing of the output either, stdout or stderr, because this can be a secret. It gets one line when the credential stops being usable or the cause changes, and none for each later request.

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

With `--replace`, the program replaces the stored token. The command asks for no other yes, because the token that the user gives is the yes. The command itself then sends the request that rotates the token, at once, and makes sure that the new one is in use. Where it is not, the command fails with exit code 69 and names the cause.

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

The program MUST NOT pass a credential as an argument or a variable of a process, and hands it over through a pipe or a file. `agents-bunker run` writes no core dump of itself. Before it reads a secret, the gateway makes sure that it writes no core dump, and that no other process of the user can start to trace it or read its memory. Where the kernel refuses this to the gateway, the gateway opens no port and exits with 69. Where it refuses to turn off the dump of `agents-bunker run`, that command exits with 70. Both stop before they read a secret. The protection of the gateway holds beside `jail:network-and-processes-are-shared`, which closes the memory to a session. It does not cover the administrator of the host, or a debugger that started the gateway.

#### Scenario: A look at the processes

- GIVEN in a first test, an `agents-bunker run` runs. In a second one, the gateway runs, and in a third one, the gateway renews a made-up token, and a second service takes its token from a `command`
- WHEN another process of the user ends the `agents-bunker run` with SIGABRT. In the second test, it tries to read the memory of the gateway and to trace it, tries both also with a program that has no such protection, and then ends the gateway with SIGABRT. In the third one, it lists the arguments of every process during the renewal, and a request to the second service after the renewal makes the gateway start the command, which writes down its own variables
- THEN the kernel writes no dump of `agents-bunker run`. In the second test, the read and the trace of the gateway fail, and the kernel writes no dump of it. For the other program, the read and the trace work where the host allows it. In the third test, no part of the key or the renewed token is in the list or in the variables of the command

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=tokens::run_writes_no_core_dump) | test(=tokens::gateway_is_closed_to_other_processes) | test(=tokens::credential_is_in_no_process_list)'`

### `tokens:token-state-is-visible` — The state of each token is visible

When the user runs `agents-bunker doctor tokens`, the program MUST print the source, the kind, and, where the service gives one, the expiry date of each credential.

It warns when `key_created` is more than 365 days ago.

The check `secret-files-private` fails where the mode of a file that a service names as the `file` of a secret source or as its `key`, or of the configuration of rclone that a storage service uses, lets the group or another user read it. The output names the file and the command that corrects it, `chmod go= <file>`. Where the file is a link, the mode of its target counts. A session starts all the same. For the `file` of `logins.<agent>`, the check fails in each case where `tokens:agent-login-has-a-source` stops the start, and names the same correction. The check `token-present` fails where the `file` of a secret source or a `key` is missing or cannot be read.

#### Scenario: A key that is a year old

- GIVEN `services.github.key_created` is 400 days ago
- WHEN the user runs `agents-bunker doctor tokens`
- THEN the line of GitHub says `app`, names the source of the key, and warns about its age

#### Scenario: A secret file that others can read

- GIVEN `services.jira.token` names a file that is a link, and its target has the mode 0640. The configuration of rclone of a storage service has the mode 0644
- WHEN the user runs `agents-bunker doctor tokens`, then `agents-bunker run -- true`, and then the first command again after `chmod go=` on both files
- THEN the first exit code is 78, and the output names both files and `chmod go=`, the second one is 0, and `secret-files-private` passes at the end

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=tokens::token_state_is_visible) | test(=tokens::secret_file_of_others_is_named)'`

### `tokens:short-lived-token-is-renewed` — A short-lived token is renewed

Where a service file has a `credential.renew` table and the user gives its secret, the program MUST renew the token at the interval of that table, at the start of the gateway, and when a change of the configuration adds the service or changes its secret.

At the login of the user, this renewal passes or fails before the gateway opens a port. A failed renewal does not keep the gateway from starting.

#### Scenario: A long session

- GIVEN a service file renews its token every 45 minutes
- WHEN a session sends a request each minute for three hours
- THEN no request fails because a token expired

Verify: `cargo nextest run --test acceptance -E 'test(=tokens::short_lived_token_is_renewed)'`

### `tokens:failed-renewal-keeps-the-token` — A failed renewal keeps the token

If a renewal fails, then the program MUST keep the current token in use and try again before that token expires. After the configuration names another secret, the token of the earlier one is no longer in use. Where the service has no usable token, the gateway tries again for the next request that comes at least 10 seconds after the end of the last try. An earlier request gets its answer at once. A request that comes while the service has no usable token and a renewal runs waits for the result. A request that renews or rotates a token counts as failed where its whole answer is not there after 30 seconds, the connection included.

#### Scenario: The service does not answer

- GIVEN a renewal is due, and the token server refuses each connection. In the second part, a service has a `signing_key` and no token, its token server takes each request and never answers, and a second service has a plain token
- WHEN the renewal runs. In the second part, the gateway starts, and as soon as both ports are open, a client sends an allowed read to each of the two services
- THEN the current token stays in use, and `agents-bunker doctor tokens` warns with its expiry date. In the second part, both ports are open within 60 seconds after the start. The read of the second service passes, and the answer of the first one is 503 and says `the renewal of the token failed`. The token server received only one request

Verify: `cargo nextest run --test acceptance -E 'test(=tokens::failed_renewal_keeps_the_token)'`
