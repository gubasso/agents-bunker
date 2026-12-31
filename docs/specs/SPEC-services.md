# Services Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`services:service-starts-from-a-template` — A service starts from a template](#servicesservice-starts-from-a-template--a-service-starts-from-a-template)
  - [`services:service-values-are-the-users` — A shipped file holds no value of a user](#servicesservice-values-are-the-users--a-shipped-file-holds-no-value-of-a-user)
  - [`services:each-action-is-a-setting` — Each action is a setting](#serviceseach-action-is-a-setting--each-action-is-a-setting)
  - [`services:reads-pass-by-default` — A read passes by default](#servicesreads-pass-by-default--a-read-passes-by-default)
  - [`services:writes-need-a-listed-project` — A write needs a listed project](#serviceswrites-need-a-listed-project--a-write-needs-a-listed-project)
  - [`services:git-servers-over-ssh-are-served` — A git server over SSH is served with no key in the jail](#servicesgit-servers-over-ssh-are-served--a-git-server-over-ssh-is-served-with-no-key-in-the-jail)
  - [`services:locked-key-comes-from-the-ssh-agent` — A locked key comes from the ssh-agent of the user](#serviceslocked-key-comes-from-the-ssh-agent--a-locked-key-comes-from-the-ssh-agent-of-the-user)
  - [`services:refused-push-never-reaches-an-ssh-server` — A refused push never reaches an SSH server](#servicesrefused-push-never-reaches-an-ssh-server--a-refused-push-never-reaches-an-ssh-server)
  - [`services:server-commands-pass-by-name` — A command of a git server passes by name](#servicesserver-commands-pass-by-name--a-command-of-a-git-server-passes-by-name)
  - [`services:clones-stay-unchanged` — A clone keeps its address](#servicesclones-stay-unchanged--a-clone-keeps-its-address)
  - [`services:session-gets-only-enabled-services` — A session gets the settings of the enabled services only](#servicessession-gets-only-enabled-services--a-session-gets-the-settings-of-the-enabled-services-only)
  - [`services:list-names-each-rule` — Service list names each rule](#serviceslist-names-each-rule--service-list-names-each-rule)
  - [`services:explain-decides-without-sending` — Explain decides a request and does not send it](#servicesexplain-decides-without-sending--explain-decides-a-request-and-does-not-send-it)
  - [`services:test-sends-one-request` — Service test sends one real read](#servicestest-sends-one-request--service-test-sends-one-real-read)
  - [`services:one-service-sets-the-client` — Only one service sets each client setting](#servicesone-service-sets-the-client--only-one-service-sets-each-client-setting)
  - [`services:project-names-compare-loosely` — Project names compare without case](#servicesproject-names-compare-loosely--project-names-compare-without-case)
  - [`services:ssh-server-is-verified` — The identity of an SSH server is verified](#servicesssh-server-is-verified--the-identity-of-an-ssh-server-is-verified)

<!--TOC-->

## Purpose

What an agent can do on each kind of service, how the user changes it for one project, and how the tools of the agent reach the service. The decision and the refusal of a request belong to `SPEC-gateway.md`, credentials to `SPEC-tokens.md`, and storage to `SPEC-storage.md`. The actions of each service, their defaults, and the fields of a service file are in [the interface contract](./SPEC-services/interface-contract.md).

## Requirements

### `services:service-starts-from-a-template` — A service starts from a template

Where the configuration holds a table `services.<name>`, the program MUST serve it by the service file that `template` names, or by the file of the same name, and by the values of the table.

Two services can use one template, each with its own name and port.

#### Scenario: Two servers of one kind

- GIVEN two tables use the template `gitlab` with different addresses and ports, and one has `client_settings = false`
- WHEN the user runs `agents-bunker service list`
- THEN both are in the output, each with its own address and port

Verify: `cargo nextest run --test acceptance -E 'test(=services::service_starts_from_a_template)'`

### `services:service-values-are-the-users` — A shipped file holds no value of a user

Each shipped service file MUST leave the address of a private server, each repository name, and each credential source to the configuration.

#### Scenario: An address is missing

- GIVEN a table uses the template `jira` with no `url`
- WHEN the user runs `agents-bunker doctor config`
- THEN the output names `services.<name>.url` as missing, and the exit code is 78

Verify: `cargo nextest run --test acceptance -E 'test(=services::service_values_are_the_users)'`

### `services:each-action-is-a-setting` — Each action is a setting

The program MUST let the user allow or refuse each action that the service file names under `allow`, in general and for one project. The user documentation states one limit: a refusal for one project counts only for a request that names the project by its present name. A read with its number, where the service file has no lookup for it, a request with an old name after a rename, or a read that covers many projects, such as a search or a GraphQL query, does not name it. The way out is a credential that cannot reach the project.

#### Scenario: A push for one repository

- GIVEN `services.github.projects."acme/foo".allow.push` is `true`, and the credential can write. In the test of a setting that refuses, `services.github.allow.comments` is `false`, and the service file allows comments
- WHEN an agent pushes to `acme/foo` and to `acme/bar`. In the test of a setting that refuses, it comments on an issue of `acme/foo`
- THEN the first push passes, and the second is refused. In the test of a setting that refuses, the comment is refused, and the reason names `services.github.allow.comments`

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=services::each_action_is_a_setting) | test(=services::setting_refuses_what_the_file_allows)'`

### `services:reads-pass-by-default` — A read passes by default

Where no setting refuses it, the gateway MUST allow each read of a service, whether the configuration lists the project or not. This does not cover a request that the service file names in no rule, or refuses with the action `never`.

#### Scenario: A public repository of another owner

- GIVEN GitHub is enabled, and `other/lib` is not in the configuration
- WHEN an agent clones it and reads its issues
- THEN both pass

Verify: `cargo nextest run --test acceptance -E 'test(=services::reads_pass_by_default)'`

### `services:writes-need-a-listed-project` — A write needs a listed project

Where a service has projects, the gateway MUST allow a write only for a project that the configuration lists under `services.<name>.projects`.

The value `true` at the user level opens an action for each listed project, and never for another one.

A project name can end in `/*` to list every project of an owner, also one with more slashes in its name. For each action, the longest matching name that sets it wins. A value `false` for a project also holds for each name below it, for a read too. A name is below a project where a part of it up to a `/` names that project. So `acme/foo/hooks/1` is below `acme/foo`, and `acme/foobar` is not. The comparison is that of `services:project-names-compare-loosely`. Below a refused project, a longer name wins over the refusal only by a setting that names it, or by a pattern below the project, such as `acme/foo/*`. A wider pattern, such as `acme/*`, and a value of the whole service never win. A value `true` and the place in the list hold for no name below the project. The user documentation says that on a git server where a repository can stand below another one, the refusal also holds for the lower one, until a setting names it.

#### Scenario: A comment on a foreign project

- GIVEN `issues` is `true` at the user level, and `other/lib` is not listed
- WHEN an agent comments on an issue of `other/lib`
- THEN the answer is 403, and the reason says that the project is not listed

#### Scenario: A change that names two projects

- GIVEN `acme/foo` is listed, `acme/bar` is not, and two rules of a service file name the change `linkItems`, one with the field `itemId` and one with `otherItemId`
- WHEN a client sends that change for two items of `acme/foo`, then for one of each project, then one request with both changes under aliases, and then the first change again with the ids in its text
- THEN only the first one reaches the service, the next two reasons say that `acme/bar` is not listed, and the last one names the field and `variables`

#### Scenario: A merge request into another project

- GIVEN `acme/foo` on GitLab is listed, and `other/lib` is not
- WHEN a client creates a merge request in `acme/foo` with the id of `other/lib` as `target_project_id` in the body, then in the query, then with the id of `acme/foo` in the body and of `other/lib` in the query, and then with no such field and with a text that quotes its name
- THEN the first three answers are 403, the reason for the second one names the field, and the last request reaches the forge

#### Scenario: A path below a refused project

- GIVEN a rule of the service `work` with the action `delete` has the path `/repos/{project}`. `delete` is `true` for `acme/*` and for `acme/foo/hooks/2`, and `false` for `acme/foo` and for `acme/bar/*`
- WHEN a client sends a `DELETE` to `/repos/acme/foo/hooks/1`, to `/repos/Acme/Foo.git/hooks/1`, to `/repos/acme/bar.git/hooks/1`, to `/repos/acme/foo/hooks/2`, and to `/repos/acme/foobar/hooks/1`. In the test of `explain`, the user only runs `agents-bunker service explain` for the first request
- THEN the first three answers are 403, and the service received only the other two requests. The first two reasons name `services.work.projects."acme/foo".allow.delete`, and the third one names `services.work.projects."acme/bar/*".allow.delete`. In the test of `explain`, the output says `refused`, and it names `services.work.projects."acme/foo".allow.delete`

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=services::writes_need_a_listed_project) | test(=services::change_of_two_projects_needs_both) | test(=services::refusal_holds_below_a_project) | test(=services::explain_names_the_refused_project)'`

### `services:git-servers-over-ssh-are-served` — A git server over SSH is served with no key in the jail

Where a service has an `ssh://` address and a `key`, the gateway MUST log in to the server on the host and give the agent the repository at a local HTTP address.

Where the server refuses the key or the repository, the gateway answers 403 with a text that names the server. A repository that does not exist counts as refused. The text says that this server refused the key or the repository, and that no setting of agents-bunker did. This holds for a push too, where the key can only read.

#### Scenario: A bare server

- GIVEN a service uses the template `git` with an `ssh://` address and a key, and `jail.show` opens the folder of the key
- WHEN an agent runs `git clone` with the SSH address of the server, and in a second test, a program of the host replaces the key file during a session
- THEN the clone passes, and in the second test, the key file is not in the jail, before and after the change

#### Scenario: A repository that the key cannot read

- GIVEN a service uses the template `git` with an `ssh://` address, and the server refuses its key for `tools/bar.git`
- WHEN an agent runs `git fetch` in a clone of it
- THEN the fetch fails with the status 403, and the text names the server, says that it refused the key or the repository, and names no setting

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=services::git_servers_over_ssh_are_served) | test(=tokens::secret_file_is_hidden_in_the_jail) | test(=services::refused_key_is_no_setting)'`

### `services:locked-key-comes-from-the-ssh-agent` — A locked key comes from the ssh-agent of the user

Where the `key` of a service has a passphrase, the gateway MUST use the key through the ssh-agent of the user on the host, and never ask for the passphrase.

When the gateway starts, it takes the path of the ssh-agent from its variable `SSH_AUTH_SOCK`, which the service gets from the systemd user manager. If no ssh-agent answers there, or the ssh-agent does not hold the key, then the gateway answers an allowed request with 503, names the service, says that the key is locked, and names the command `ssh-add <key>` for the user.

#### Scenario: A key that is not loaded

- GIVEN the key of a git server has a passphrase, and the ssh-agent does not hold it
- WHEN an agent runs `git fetch`, the user runs `ssh-add <key>`, and the agent runs `git fetch` again
- THEN the first fetch fails with the name of the service and the command, the second passes, and no socket of the ssh-agent is in the jail

Verify: `cargo nextest run --test acceptance -E 'test(=services::locked_key_comes_from_the_ssh_agent)'`

### `services:refused-push-never-reaches-an-ssh-server` — A refused push never reaches an SSH server

While `push` is refused for a repository, the gateway MUST ask the SSH server only to send data.

#### Scenario: A key with write access

- GIVEN the key can write on the server, and `push` is refused
- WHEN an agent runs `git push`
- THEN the push is refused, and the server received no request to take data

Verify: `cargo nextest run --test acceptance -E 'test(=services::refused_push_never_reaches_an_ssh_server)'`

### `services:server-commands-pass-by-name` — A command of a git server passes by name

When the user or an agent runs `agents-bunker service command <service> <command>`, the gateway MUST run it on the SSH server only when the service file lists that command and its action is allowed.

#### Scenario: A command that the file does not list

- GIVEN a service file lists the command `info` with the action `read`
- WHEN an agent runs `agents-bunker service command work info`, and then `reboot` with the same command
- THEN the first passes, and the second is refused before the gateway contacts the server

Verify: `cargo nextest run --test acceptance -E 'test(=services::server_commands_pass_by_name)'`

### `services:clones-stay-unchanged` — A clone keeps its address

When git in the jail opens an address of an enabled git service, the program MUST send it to the gateway and leave the configuration of the clone unchanged.

The git settings of each service file, each tool file, and the caller all apply together. In each session, the program also gives git `push.default` = `current`, as one more pair of `GIT_CONFIG_COUNT`, `GIT_CONFIG_KEY_<n>`, and `GIT_CONFIG_VALUE_<n>`, because git cannot save the remote branch of a new branch in the read-only `.git/config`, and a plain `git push` then refuses. It is the first pair, so each other one with this key wins. A `GIT_CONFIG_COUNT` that the configuration sets, with its pairs, replaces only that of the caller, and the pairs of the program, the service files, and the tool files stay.

The user documentation says to set one-time settings and remotes on the host. It says that with no saved remote branch, `git status` compares with none, and a plain `git pull` needs the name of the remote and the branch. It says that with `git push -u` or `push.autoSetupRemote`, the push reaches the remote, and git also prints that it cannot write `.git/config`, because it cannot save the remote branch. It says that a `push.default` in a file, such as `~/.gitconfig`, does not count in a session, and that the way out is a pair of the caller.

#### Scenario: A clone of the host

- GIVEN a clone on the host has the remote `git@github.com:acme/foo.git`
- WHEN an agent runs `git fetch` in it
- THEN the fetch passes through the gateway, and `.git/config` is unchanged

#### Scenario: A plain push of a new branch

- GIVEN the caller sets one pair, for `user.name`, and the remote of a clone is a local bare repository in the write set
- WHEN in a second test, a session makes a branch with a commit and runs a plain `git push`, and one more session with another pair, `Push.Default` = `nothing`, does the same
- THEN only the first push passes, to a branch with the same name. `git config user.name` gives the value of the caller, and `.git/config` is unchanged

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=services::clones_stay_unchanged) | test(=services::plain_push_of_a_new_branch_passes)'`

### `services:session-gets-only-enabled-services` — A session gets the settings of the enabled services only

When a session starts, the jail MUST set the variables and show the client files of each enabled service with `client_settings`, and of no other one.

The client files are apart from those of the user, and the variables hold a dummy in place of each credential.

A session can write each folder of `session.folders`, and its files stay for the next session, also a file that `session.files` puts there, with one limit. At each start of a session, the program leaves that file where each top-level key of `content` holds its value, and writes the whole file new in each other case. A missing file, a link, and a file that is too large or that the program cannot read count as the other case, by `jail:links-stay-links` for a link. The program never writes back content of a session. The user documentation says when a setting in such a file, for example an alias of `gh`, gets lost: a session changed a key of the program, or the value of the program changed. The program creates the folder with the mode 0700 before the start. It is never the folder with the user's own login of that tool. The user documentation says that a session can change the settings that a later session uses there.

#### Scenario: Only one service

- GIVEN only Firecrawl is enabled
- WHEN the user runs `agents-bunker run -- env`
- THEN the output holds the variables of Firecrawl with a dummy key, and none of GitHub

#### Scenario: A setting of gh that stays

- GIVEN GitHub is enabled, and the user has a login and settings of `gh` on the host
- WHEN a session runs `gh alias set look 'pr view'`, and the next one runs `gh alias list`
- THEN the output names `look`, and the files of the user are unchanged

#### Scenario: A file of the program in a client folder

- GIVEN GitLab is enabled, and a session put a link to a file of its project in the place of the configuration file of `glab` in `GLAB_CONFIG_DIR`. In the second part, `jail.write` holds `~/.tool/`, which holds the file `a.toml` of the user, `~/s` is a link to `~/.tool`, and an enabled service has the client file `~/s/a.toml`
- WHEN the next session starts. In the second part, the user runs `agents-bunker run -- true`
- THEN the configuration file is no link and holds the content of the service file, and the file of the project is unchanged. In the second part, the exit code is 78, stderr names `~/s/a.toml`, `~/s`, and `~/.tool`, and `~/.tool/a.toml` on the host is unchanged

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=services::session_gets_only_enabled_services) | test(=services::client_file_in_a_folder_of_the_sessions_stays_or_comes_new) | test(=shipped_files::setting_of_gh_stays_for_the_next_session)'`

### `services:list-names-each-rule` — Service list names each rule

When the user runs `agents-bunker service list`, the program MUST print each enabled service with its port, each address that it reaches, and each rule with its reason and, where it has one, its source.

For a storage service, it prints the remote in place of an address. The text output also says that the gateway refuses each other request. Where no service is enabled, it says that.

#### Scenario: Read the rules of one service

- GIVEN GitHub and Jira are enabled
- WHEN the user runs `agents-bunker service list jira --json`
- THEN the output holds only Jira, and each of its rules has a `reason`

#### Scenario: A forge with two addresses and a storage service

- GIVEN GitHub and a storage service are enabled, and a rule of GitHub has a `source`
- WHEN the user runs `agents-bunker service list`
- THEN the output names each address of GitHub, that source, the remote of the storage service, and the refusal of each other request

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=services::list_names_each_rule) | test(=services::list_names_each_address_and_source)'`

### `services:explain-decides-without-sending` — Explain decides a request and does not send it

When the user runs `agents-bunker service explain <method> <url>`, the program MUST print whether the gateway allows it, the rule, the setting with its level, and how to change it, and never send the request.

To decide a request with an id, it can ask for the project by `gateway:body-can-name-the-project`.

#### Scenario: Why a release is refused

- GIVEN `releases` has its default
- WHEN the user runs `agents-bunker service explain POST https://github.com/acme/foo/releases`
- THEN the output says `refused`, names `services.github.allow.releases` with the level `default`, and the service received nothing

Verify: `cargo nextest run --test acceptance -E 'test(=services::explain_decides_without_sending)'`

### `services:test-sends-one-request` — Service test sends one real read

When the user runs `agents-bunker service test <name>`, the program MUST send one read through the gateway and exit with 0 only when the service gives the expected answer.

The output of a test that passed says only that the service answers this read. The user documentation says so, and that the server refuses the first push where the credential can only read.

Where the `path` of `test` in the service file holds `{project}`, as for a git server, `--project` names a repository of the service, in the form of the clone address, with `.git` where that has it. Without `--project`, the command sends nothing and exits with 64, and the message shows the whole command, `agents-bunker service test <name> --project <repository>`. For each other service, `--project` is a usage error, and the message says that this service needs no project and shows the command without it. For a service with `{project}`, an answer 403 or 404 of the server means that the repository does not exist, or that the server or the credential does not allow this read, and the output says so. Over SSH, the output gives the text of `services:git-servers-over-ssh-are-served` in its place. After such a test that passed over HTTPS, the text output also says that it does not prove the token where the repository is public. Where a setting refuses the read, the output names that setting, and says that the gateway refused it and not the service.

A read can change one kind of server. Where a gitolite server gives the key the right `C` for a name that does not exist, a read of this name, such as a clone, can create an empty repository. So can this test after a typing mistake in `--project`. The user documentation states this risk, and that it comes from the public page of gitolite and was not tried. It says to take that right from the key that agents-bunker uses.

#### Scenario: An expired token

- GIVEN the token of Jira is expired
- WHEN the user runs `agents-bunker service test jira`
- THEN the exit code is 69, and the output says that the service refused the token

#### Scenario: A git server that is tested with a repository

- GIVEN the service `work` uses the template `git` with an `https://` address, and its token can read only `tools/foo.git`
- WHEN the user runs `agents-bunker service test work`, then the same with `--project tools/foo.git`, then with `--project tools/bar.git`, and then with `--project tools/foo.git` and `services.work.allow.read = false`
- THEN the first exits with 64 and shows the command with `--project`, and the second exits with 0 and names the limit of a public repository. The third exits with 69 and names `tools/bar.git`, and the last exits with 69 and names `services.work.allow.read`. The server receives nothing from the first and the last

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=services::test_sends_one_request) | test(=services::test_of_a_git_server_reads_one_repository)'`

### `services:one-service-sets-the-client` — Only one service sets each client setting

If two enabled services with `client_settings` set the same variable, client file, or entry of `git.config` to different values, then the program MUST reject the configuration. The message names both services, what they share, and `client_settings = false` for one of them as the way out. This holds for two services with one template and for two with different service files. A variable under `session.folders` counts too. Two client files are the same where they have the same path, with the value of each variable in it. Two entries of `git.config` are the same where git reads them as one key.

A service with `client_settings = false` sets no variable, no client file, and no entry of `git.config`. Its git addresses and its local address still work.

#### Scenario: Two servers of one forge

- GIVEN two services use the template `gitlab`, and the second has `client_settings = false`. In the second part, two services have different service files, which share only the client file `~/.foo.toml`, each with its own address in it
- WHEN a session starts, and later the user gives the second one `client_settings = true` and runs `agents-bunker run -- true`. In the second part, the user runs `agents-bunker run -- true`, and then again with `client_settings = false` for one of the two
- THEN the client of the forge uses the first server, and `git fetch` passes for clones of both. The later command exits with 78, and stderr names both services and `client_settings = false`. In the second part, the first exit code is 78, and stderr names both services, `~/.foo.toml`, and `client_settings = false`. The second one is 0

Verify: `cargo nextest run --test acceptance -E 'test(=services::one_service_sets_the_client)'`

### `services:project-names-compare-loosely` — Project names compare without case

The gateway MUST compare a project name without regard to case and without an end of `/` or `.git`, however often it stands there. So `acme/foo/.git` and `acme/foo.git.git` are `acme/foo`. Where the gateway looks if a value `false` holds for a name, an end of `.git` counts in no part of the name, neither in the request nor in the setting. So a refusal of `acme/foo`, of `acme/foo/*`, or of `acme/foo/hooks/1` also holds for `Acme/Foo.git/hooks/1`. A value `true` counts for the name or the pattern as the user wrote it, apart from capitals and its own end of `/` and `.git`.

This holds only for the name of a project of a forge, a git server, or Jira. In a path of a storage service, capitals count.

#### Scenario: Another spelling

- GIVEN `push` is allowed for `acme/*` and refused for `acme/foo`
- WHEN an agent pushes to `Acme/Foo.git`, to `acme/foo/.git`, and to `acme/foo.git.git`
- THEN each push is refused

Verify: `cargo nextest run --test acceptance -E 'test(=services::project_names_compare_loosely)'`

### `services:ssh-server-is-verified` — The identity of an SSH server is verified

If the host key of an SSH server is not in the known hosts of the user, or differs from it, then the gateway MUST refuse the connection and name the server.

#### Scenario: A changed host key

- GIVEN the known hosts of the user hold another key for the server
- WHEN an agent runs `git fetch`
- THEN the fetch fails, the message names the host key, and the credential was not used

Verify: `cargo nextest run --test acceptance -E 'test(=services::ssh_server_is_verified)'`
