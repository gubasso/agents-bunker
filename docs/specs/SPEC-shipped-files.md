# Shipped Files Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`shipped-files:product-knowledge-is-only-in-files` — Product knowledge is only in catalog files](#shipped-filesproduct-knowledge-is-only-in-files--product-knowledge-is-only-in-catalog-files)
  - [`shipped-files:forges-and-services-are-shipped` — The catalog covers a first set of services](#shipped-filesforges-and-services-are-shipped--the-catalog-covers-a-first-set-of-services)
  - [`shipped-files:server-tools-are-limited` — A gitolite server gives its list and no change](#shipped-filesserver-tools-are-limited--a-gitolite-server-gives-its-list-and-no-change)
  - [`shipped-files:four-agents-are-shipped` — The catalog covers four agents](#shipped-filesfour-agents-are-shipped--the-catalog-covers-four-agents)
  - [`shipped-files:codex-commands-cannot-read-the-login` — The commands of Codex cannot read its login](#shipped-filescodex-commands-cannot-read-the-login--the-commands-of-codex-cannot-read-its-login)
  - [`shipped-files:starting-set-of-tools` — The catalog has a starting set of tools](#shipped-filesstarting-set-of-tools--the-catalog-has-a-starting-set-of-tools)
  - [`shipped-files:direnv-trust-stays-in-the-jail` — direnv loads inside the jail with no change of the trust of the host](#shipped-filesdirenv-trust-stays-in-the-jail--direnv-loads-inside-the-jail-with-no-change-of-the-trust-of-the-host)
  - [`shipped-files:shipped-tool-file-is-proven` — A shipped large file tool works through the gateway](#shipped-filesshipped-tool-file-is-proven--a-shipped-large-file-tool-works-through-the-gateway)
  - [`shipped-files:daily-work-passes-by-default` — The daily work passes on a listed project](#shipped-filesdaily-work-passes-by-default--the-daily-work-passes-on-a-listed-project)
  - [`shipped-files:risky-actions-are-refused-by-default` — A risky action is refused by default](#shipped-filesrisky-actions-are-refused-by-default--a-risky-action-is-refused-by-default)
  - [`shipped-files:gitlab-commands-count-as-actions` — A command in a GitLab text counts as its action](#shipped-filesgitlab-commands-count-as-actions--a-command-in-a-gitlab-text-counts-as-its-action)
  - [`shipped-files:push-covers-every-way-to-change-a-ref` — A push is each way to change a ref](#shipped-filespush-covers-every-way-to-change-a-ref--a-push-is-each-way-to-change-a-ref)
  - [`shipped-files:gh-works-inside-a-clone` — gh works inside a clone with no extra flag](#shipped-filesgh-works-inside-a-clone--gh-works-inside-a-clone-with-no-extra-flag)
  - [`shipped-files:github-app-tokens-are-renewed` — The token of a GitHub App is renewed](#shipped-filesgithub-app-tokens-are-renewed--the-token-of-a-github-app-is-renewed)
  - [`shipped-files:gitlab-token-is-rotated` — The token of a GitLab service account is rotated](#shipped-filesgitlab-token-is-rotated--the-token-of-a-gitlab-service-account-is-rotated)
- [Unenforced](#unenforced)

<!--TOC-->

## Purpose

What the files that come with the program promise for each named agent, tool, and service. Every other spec holds for any product, and only this one gives a rule to a named one. A user can replace each of these files, by `catalog:user-file-replaces-the-shipped-one`. The names, the ports, and the actions of each file are in [the interface contract](./SPEC-shipped-files/interface-contract.md).

## Requirements

### `shipped-files:product-knowledge-is-only-in-files` — Product knowledge is only in catalog files

The program MUST take each fact about a named agent, tool, or service from a catalog file, and behave the same for a file of the user.

rclone is the one exception, because the program uses it to reach a storage service.

#### Scenario: A copy under another name

- GIVEN the user copies the shipped file of a forge to a new name and enables only the copy
- WHEN an agent uses that service
- THEN each request gets the same decision as with the shipped file

Verify: `cargo nextest run --test acceptance -E 'test(=shipped_files::product_knowledge_is_only_in_files)'`

### `shipped-files:forges-and-services-are-shipped` — The catalog covers a first set of services

The program MUST ship a service file for each of GitHub, GitLab, Firecrawl, Jira, a plain git server, a gitolite server, and a storage service.

No shipped service file lets the request of Git LFS for a transfer pass, `POST` to an address that ends in `info/lfs/objects/batch`, with any setting and also for a download. Its answer can hold the token of the service, by `answers:answer-carries-no-login`.

#### Scenario: Read the set

- GIVEN a fresh installation
- WHEN the user runs `agents-bunker catalog list services`
- THEN each of the seven names is in the output

#### Scenario: An address of Jira that the file does not name

- GIVEN a made-up service uses the shipped Jira file with its defaults
- WHEN a client sends `GET /rest/api/2/myself`, `POST /rest/api/1.0/render`, and `GET /rest/other/1.0/list`
- THEN the service receives the first two, and the answer to the third is 403

#### Scenario: A request of Git LFS

- GIVEN three made-up services use the shipped files of GitHub, GitLab, and the plain git server, each with the listed project `acme/foo` and with `push = true`
- WHEN a client sends `POST /acme/foo.git/info/lfs/objects/batch` to each, with a JSON body that asks for a download
- THEN each answer is 403, and no service received anything

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=shipped_files::forges_and_services_are_shipped) | test(=shipped_files::jira_has_rules_for_its_addresses_only)'`

### `shipped-files:server-tools-are-limited` — A gitolite server gives its list and no change

Where no setting allows more, the shipped gitolite file MUST allow the command `info` and refuse each command that creates, forks, deletes, or changes the permissions of a repository.

#### Scenario: The repository list

- GIVEN a service uses the template `gitolite` with its defaults
- WHEN an agent runs `agents-bunker service command work info`, and then `create new/repo` with the same command
- THEN the first prints the list of the server, and the second is refused with the name of its setting

Verify: `cargo nextest run --test acceptance -E 'test(=shipped_files::server_tools_are_limited)'`

### `shipped-files:four-agents-are-shipped` — The catalog covers four agents

The program MUST ship an agent file for each of Claude Code, Codex, pi, and OpenCode. The first release waits for [the check with a real login](./SPEC-shipped-files/interface-contract.md#the-check-of-the-shared-login).

#### Scenario: A first session of each agent

- GIVEN the agent has a login from an earlier session. `~/.claude` and `~/.claude-work` on the host each hold a plugin with a skill, and files in `plugins/data` and `plugins/marketplaces/foo/.git`
- WHEN the user starts it with `agents-bunker run`, and starts Claude Code once more with `CLAUDE_CONFIG_DIR` set to `~/.claude-work`
- THEN the agent answers a prompt, edits a file of the project, and its state is still there in the next session. Claude Code can use the skill both times, and no command can read the files in `data` or `.git`

Verify: `cargo nextest run --test acceptance -E 'test(=shipped_files::four_agents_are_shipped)'`

### `shipped-files:codex-commands-cannot-read-the-login` — The commands of Codex cannot read its login

The agent file of Codex MUST make Codex refuse to each command that it runs the whole folder of the sessions, which holds its login and the logins of its MCP servers, also where an agent file of the user extends `codex`. This covers a missing login file, and a login that comes or changes while a command runs. The file also holds the argument `--config=features.shell_snapshot=false`. Otherwise Codex copies the state of a shell outside its own sandbox, and a startup file that a command planted in the home folder can read the login there.

This holds for Codex 0.180.0 and later that `agents-bunker run` starts, as long as the user keeps the entry of agents-bunker in the menu `/permissions`. The user documentation names 0.180.0 as the lowest version of Codex, and says that with an older one, a session can possibly read the Codex login. It says that each other entry, `Read Only` too, opens the login to the commands of the session after the next `/new`, with no message and no question, and that the entry of agents-bunker chosen again closes it at once. It says that the same helps where a service with a socket fails after another entry. It names the way to be asked before each command while the login stays closed: a line in the `config.toml` of the sessions that marks the project as untrusted. Codex then shows one dialog at the start, and skips the settings, the hooks, and the exec policies of the project. Its skills still load. `codex exec` then runs no command unless the approval is `never`. Where the user documentation says how to start Codex, it names a risk. A caller opens the logins of the sessions to the commands with `--sandbox`, with the option that turns the sandbox off, with an own value for the setting that refuses the folder, or with the copy of the shell state turned on again. An agent file that extends `codex` does the same with such a value in its `args`. The user documentation says that with another `CODEX_HOME` under `env`, each command can read a login of Codex there. The login of the host in `~/.codex` stays hidden where no line names it, by `agents:agent-uses-no-server-outside`. Where the caller chose another folder of the host, its login is open in the same way. The user documentation says that in another session, the command that starts Codex can read that login itself, where the configuration lists Codex.

With this setting, a command of Codex sees only its own processes. Codex sets no other limit on its commands. They get the variables of the enabled services, write what the jail lets them write, and reach the network. The settings that Codex hands on hold no secret value.

#### Scenario: A command prints the login files

- GIVEN `~/.local/share` is a link, Codex runs in the jail, and the folder of its sessions holds its login and no logins of MCP servers
- WHEN it runs `cat` on the login as a shell command, through the link, the real path, and `$CODEX_HOME`, and another command waits until the second file comes by a rename and then reads it. A command also writes a `~/.bashrc` that copies the login into the project, and a new conversation in the same terminal runs a command
- THEN each read fails, the project holds no login, and Codex still answers the next prompt

#### Scenario: A command of Codex works as in the jail

- GIVEN GitHub is enabled, and Codex runs in the jail in a project
- WHEN it runs `gh api user`, and then writes a file in the project, each as a shell command
- THEN both pass

#### Scenario: An agent file of the user with two login files

- GIVEN an agent file of the user extends `codex` and names two files under `login.files`, both in the folder of the sessions
- WHEN Codex runs with that agent file, and runs `cat` on each of them as a shell command
- THEN both reads fail

Verify: reviewer confirms that the scenario passed with the real Codex and a real login for each release that `tests:person-runs-the-release-checks` names

### `shipped-files:starting-set-of-tools` — The catalog has a starting set of tools

The program MUST ship a tool file for each of direnv, Nix, uv, cargo, prek, just, git-annex, and rclone.

A shipped tool file opens only caches and data for writing, and never the settings or the programs that the host uses. The toolchains are read-only. Where the cache of a tool holds a program that the host starts, the file gives the sessions a cache of their own. A shipped tool file never shows a whole folder that can hold a login, so a login that the host creates during a session stays hidden.

#### Scenario: Read the set of tools

- GIVEN a fresh installation
- WHEN the user runs `agents-bunker catalog list tools`
- THEN each of the eight names is in the output

#### Scenario: A cache with programs, and a login that comes later

- GIVEN `tools` holds `uv`, `cargo`, and `prek`
- WHEN a session writes into the folder that `UV_CACHE_DIR`, `UV_TOOL_DIR`, `CARGO_HOME`, and `PREK_HOME` name, and then into `~/.cache/uv`, `~/.local/share/uv`, `~/.cargo`, and `~/.cache/prek`. For each shipped tool file whose tool keeps a login in a file of the home folder, the host then creates that file at its default place, and a command searches for its content
- THEN what it wrote to the first four is there in the next session, nothing changed in the last four on the host, and no search finds a login

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=shipped_files::starting_set_of_tools) | test(=shipped_files::caches_with_programs_belong_to_the_sessions) | test(=shipped_files::login_of_a_tool_that_comes_later_stays_hidden) | test(=shipped_files::login_of_a_large_files_tool_that_comes_later_stays_hidden)'`

### `shipped-files:direnv-trust-stays-in-the-jail` — direnv loads inside the jail with no change of the trust of the host

Where `tools` holds `direnv`, the jail MUST let direnv load each `.envrc` that the session can see, and leave the list of allowed files of the host unchanged.

#### Scenario: An agent changes an environment file

- GIVEN the agent changed the `.envrc` of its project
- WHEN it runs `direnv exec . true` in the jail, and the user then enters the folder on the host
- THEN the first passes, and direnv on the host still asks the user to allow the file

Verify: `cargo nextest run --test acceptance -E 'test(=shipped_files::direnv_trust_stays_in_the_jail)'`

### `shipped-files:shipped-tool-file-is-proven` — A shipped large file tool works through the gateway

The project MUST prove each shipped large file tool with a copy to and from a storage service through the gateway.

#### Scenario: A tool that cannot use a local address

- GIVEN a large file tool that fails its test through the gateway
- WHEN the project prepares a release
- THEN the release ships no tool file for it

Verify: reviewer confirms that the test of each shipped large file tool ran against a real storage service for each release that `tests:person-runs-the-release-checks` names

### `shipped-files:daily-work-passes-by-default` — The daily work passes on a listed project

Where a project is listed and no setting refuses it, each shipped forge file MUST allow issues, comments, labels, reviews that do not approve, pull requests, and merges.

The forge decides whether a merge is possible, by its own rules. The [interface contract](./SPEC-shipped-files/interface-contract.md#changes-through-graphql-on-github) lists each GraphQL change that the file `github` names. `gateway:unnamed-mutation-is-refused` refuses each other one.

Two cases on GitHub are exceptions, by `shipped-files:risky-actions-are-refused-by-default`: a review through GraphQL is refused when its text quotes `APPROVE`, and each GraphQL request when its text quotes `approveDeployments`. The same text passes through REST. The user documentation says this in one sentence.

#### Scenario: An issue for a project board

- GIVEN the default configuration, a listed project on GitHub, and a project board of the user
- WHEN an agent runs `gh issue create` with a title, a text, and `--project`
- THEN one new issue exists, the board is unchanged, stderr says that only the board did not change and that the issue exists already, and the log of the gateway has no new line

#### Scenario: A merge that the forge refuses

- GIVEN `acme/foo` is listed, `acme/bar` is not, and the forge requires an approval
- WHEN an agent merges a pull request that has none in `acme/foo`, through REST and through GraphQL, and then does the same in `acme/bar`
- THEN the first two requests reach the forge, and the agent sees the refusal of the forge, and the other two get 403 from the gateway

Verify: `cargo nextest run --test acceptance -E 'test(=shipped_files::daily_work_passes_by_default)'`

### `shipped-files:risky-actions-are-refused-by-default` — A risky action is refused by default

Where no setting allows it, each shipped forge file MUST refuse a push, a delete, an approval, a release, a tag, a webhook, a deploy key, the start of a workflow, and each request about tokens.

The gateway finds a delete in GraphQL by the mutations that the request holds, and not by a name in its text. An alias, a fragment, a second mutation in the request, or an escape in the JSON does not hide it.

On GitHub, the gateway finds an approval through GraphQL by the change `addPullRequestReview` with the word `APPROVE`, in capitals, anywhere in the body, and by the word `approveDeployments`, with the field `body` of a rule. Through REST, each review counts as an approval where its field `event` holds anything except `COMMENT` and `REQUEST_CHANGES`, with the field `body_unless` of a rule. A review with no `event` approves nothing. Where one GraphQL request holds several reviews, the project of each one must allow `approve`. The user documentation says that an approval of a deployment works only through REST. It also says that an own copy of the file which names `submitPullRequestReview` with the action `reviews` lets an approval pass, and that the safe way is to name it in the rule of `approve` too. The [interface contract](./SPEC-shipped-files/interface-contract.md#addresses-of-github-and-gitlab) names further addresses with a decision of their own.

#### Scenario: An agent approves its own work

- GIVEN the default configuration and a listed project
- WHEN an agent runs `gh pr review 1 --approve`
- THEN the answer is 403, and the reason names `approve`

#### Scenario: Each form of an approval

- GIVEN the default configuration and a listed project on GitHub, and a second one with `approve = true`
- WHEN a client approves with a REST review, in plain text, with JSON escapes, and with JSON escapes under the content type of a form, with `event` in small letters, as a number, twice with `COMMENT` first, as `event[]` in a form, as `[event]` in a form and in the query, as `event` in the query, and at the address `events` of a draft, and then with GraphQL: the value in the query, in `variables`, in the default value of a variable, and with JSON escapes, the mutation under an alias, in a fragment, and as the second one, and in one request a review with a comment for the second project and an approval for the first one
- THEN each answer is 403. The reason for the body with the type of a form prints the header to add, and each other reason names `approve`

#### Scenario: A text that quotes an approval or a delete

- GIVEN the default configuration and a listed project on GitHub
- WHEN a client sends the text `APPROVE` as a comment through REST and through GraphQL, in a REST review with the event `COMMENT` and in one with no event, and in a GraphQL review that does not approve, and then the text `deleteIssue` as a comment through GraphQL
- THEN only the GraphQL review gets 403, with a reason that names `approve`, and the others reach the forge

#### Scenario: Each form of a delete

- GIVEN the default configuration and a listed project on GitHub
- WHEN a client removes a label, an assignee, and a reviewer, each with a REST `DELETE`, and deletes a comment in the same way. Then it sends the mutation `deleteIssue` alone, under an alias, in a fragment, as the second mutation, and with JSON escapes
- THEN the first three requests reach the forge. Each other answer is 403, and each reason names `delete`

#### Scenario: A body with no clear action

- GIVEN the default configuration and a listed project on GitHub
- WHEN a client sends a review and a GraphQL request that are not valid JSON, a GraphQL request with a query that does not parse, and one with no query
- THEN each answer is 403, and the forge received nothing

Verify: `cargo nextest run --test acceptance -E 'test(=shipped_files::risky_actions_are_refused_by_default)'`

### `shipped-files:gitlab-commands-count-as-actions` — A command in a GitLab text counts as its action

If a line of a text for GitLab starts with a command of the [interface contract](./SPEC-shipped-files/interface-contract.md#commands-in-a-gitlab-text), then the shipped GitLab file MUST decide the request also by the action of that command.

GitLab runs such a command when it saves the text. The file refuses each GraphQL mutation that writes such a text, because REST does this work.

The user documentation says that a quoted command on a line of its own is refused too, also in a code block, and that a word before it lets it pass. It says that a command of `glab` that uses such a mutation gets 403, and that only the user's own copy of the service file with one more rule allows it. That copy gets no update. It also states a risk: a bot that reacts to a comment, or a workflow that runs at each comment, can start an action that the gateway does not see. This holds for each forge. An example is a comment on a pull request on GitHub that names `@copilot`. The way out is to leave that agent disabled in the repository, or to protect the branches by the rules of the forge. By the documentation of GitHub, only a user with write access to the repository can start this agent, and it can then write to the branch of that pull request.

#### Scenario: Each form of a command

- GIVEN a made-up service uses the shipped GitLab file with its defaults, and a project is listed
- WHEN a client comments `/approve` as JSON, as JSON with escapes, in the query, in a form body, on the second line, after spaces, in capitals, and as `multipart/form-data`
- THEN each answer is 403, and the service received nothing

#### Scenario: A text that only holds the word

- GIVEN the same service and project
- WHEN a client sends four comments: `docs/approve`, an address that holds `/tags/`, a line with `/approve` in its middle, and a line that starts with `/merged`
- THEN the service receives each comment, with its body unchanged

Verify: `cargo nextest run --test acceptance -E 'test(=shipped_files::gitlab_commands_count_as_actions)'`

### `shipped-files:push-covers-every-way-to-change-a-ref` — A push is each way to change a ref

Each shipped forge file MUST decide by the setting `push` each request that writes a commit or moves a ref, through git, REST, or GraphQL, except a merge of a pull request and a release, which creates its tag where none exists.

A push through git has two requests, the question for the refs and the upload. Both count as `push`, so `push = true` opens both. The wiki of a project is a git repository of its own, and so are the designs of a project on GitLab. In the files of GitHub and GitLab, a refusal of `push` or `read` for the project also holds there.

#### Scenario: A commit through the API and an agent of the forge

- GIVEN `push` is refused, and a project on GitHub is listed. In a second configuration, for GitHub and for GitLab, `push` is allowed for `acme/*` and refused for `acme/foo`
- WHEN a client creates a file with REST and then with GraphQL, gives an issue the assignee `copilot-swe-agent[bot]` in both ways and with JSON escapes under the content type of a form, and then sends `createIssue` with `agentAssignment`. With the second configuration, the client sends both requests of a push, each one directly, to `/acme/foo.wiki.git` on both forges, and to `/acme/foo.design.git` on GitLab
- THEN each answer is 403. The reason for the body with the type of a form prints the header to add. The reason for `createIssue` names `agentAssignment` as the field to leave out. Each other reason names `push`, and the reasons for the wiki and the designs also name `acme/foo`

Verify: `cargo nextest run --test acceptance -E 'test(=shipped_files::push_covers_every_way_to_change_a_ref)'`

### `shipped-files:gh-works-inside-a-clone` — gh works inside a clone with no extra flag

Where GitHub is enabled, `gh` MUST find the repository of the current clone in the jail.

The current clone is the one of the folder where `gh` runs, also when the session started in another folder. `gh` never acts on the repository of another clone.

#### Scenario: View a pull request

- GIVEN a session in a clone of `acme/foo`
- WHEN it runs `gh pr view 1`
- THEN `gh` prints the pull request, with no `--repo` flag

#### Scenario: A clone of another forge

- GIVEN GitHub and GitLab are enabled, and a session is in a clone of `acme/foo` on GitLab
- WHEN it runs `gh pr list`
- THEN `gh` fails, and GitHub received no request about `acme/foo`

Verify: `cargo nextest run --test acceptance -E 'test(=shipped_files::gh_works_inside_a_clone)'`

### `shipped-files:github-app-tokens-are-renewed` — The token of a GitHub App is renewed

Where the user gives the key of a GitHub App, the shipped GitHub file MUST make the program renew the installation token at least every 45 minutes.

Where the user documentation asks for this key, it says three things. An agent can then read each repository that the App reaches, private ones included, unless a setting `allow.read` refuses it. The list of projects limits the writes only. To limit what the token can read, the user limits the repositories in the installation of the App on GitHub.

#### Scenario: A long session

- GIVEN a session runs for three hours with a GitHub App
- WHEN an agent sends a request each minute
- THEN no request fails because a token expired

Verify: `cargo nextest run --test acceptance -E 'test(=shipped_files::github_app_tokens_are_renewed)'`

### `shipped-files:gitlab-token-is-rotated` — The token of a GitLab service account is rotated

Where the user sets `rotate = true`, the shipped GitLab file MUST make the program replace the token each week with one that is valid for two weeks.

#### Scenario: One week later

- GIVEN the token of the service account is one week old
- WHEN the program replaces it
- THEN `agents-bunker doctor tokens` shows an expiry date two weeks ahead

Verify: `cargo nextest run --test acceptance -E 'test(=shipped_files::gitlab_token_is_rotated)'`

## Unenforced

| Rule                                                 | Reviewer confirms                                                                                                                              |
| ---------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| `shipped-files:codex-commands-cannot-read-the-login` | The scenario passed with the real Codex and a real login for each release that `tests:person-runs-the-release-checks` names                    |
| `shipped-files:shipped-tool-file-is-proven`          | The test of each shipped large file tool ran against a real storage service for each release that `tests:person-runs-the-release-checks` names |
