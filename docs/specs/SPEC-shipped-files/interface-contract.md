# Shipped files interface contract

The public interface of `SPEC-shipped-files.md`: the names and the values that a user meets in the shipped files.

## Service files

These files serve `shipped-files:forges-and-services-are-shipped`.

| Name        | Port    | Address needed |
| ----------- | ------- | -------------- |
| `github`    | `48101` | no             |
| `gitlab`    | `48102` | no             |
| `firecrawl` | `48103` | no             |
| `jira`      | `48104` | yes            |
| `git`       | `48105` | yes            |
| `gitolite`  | `48106` | yes            |
| `storage`   | `48107` | no             |

The GitHub file asks for `settings.app_id` and `settings.installation_id` where the user gives a `signing_key`. The Jira file takes `settings.login`, the login name for the file of `jira`, and works without it.

The files `github` and `gitlab` name a folder of `session.folders` for the configuration of `gh` and of `glab`, in `GH_CONFIG_DIR` and `GLAB_CONFIG_DIR`.

The request `test` of the files `git` and `gitolite` is `GET /{project}/info/refs?service=git-upload-pack` with the status 200. It asks for the list of the refs, as the first request of a `git fetch` does.

The file `github` has the local host `127.0.0.3`, a socket for `gh`, and `follow_redirects`. Each other shipped file uses `127.0.0.2`.

The local address of `github` takes the REST requests of the API below `/api/v3/` and its GraphQL requests at `/api/graphql`.

### Actions

The defaults serve `shipped-files:daily-work-passes-by-default` and `shipped-files:risky-actions-are-refused-by-default`.

An action with "yes" in the column "Listed only" never passes on a project that the configuration does not list.

| Action          | Covers                                                                                                                                                                                                 | Default | Listed only | Services                       |
| --------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------- | ----------- | ------------------------------ |
| `read`          | Each read, a clone, and a fetch                                                                                                                                                                        | `true`  | no          | each one except Firecrawl      |
| `issues`        | Create and change an issue                                                                                                                                                                             | `true`  | yes         | GitHub, GitLab, Jira           |
| `comments`      | Comments, reactions, and discussion notes                                                                                                                                                              | `true`  | yes         | GitHub, GitLab, Jira           |
| `labels`        | Labels of an issue and a pull request                                                                                                                                                                  | `true`  | yes         | GitHub, GitLab, Jira           |
| `reviews`       | Reviewers, and a review that does not approve                                                                                                                                                          | `true`  | yes         | GitHub, GitLab                 |
| `pull_requests` | Create and change a pull request                                                                                                                                                                       | `true`  | yes         | GitHub, GitLab                 |
| `merge`         | Merge a pull request. On GitLab, also remove its source branch with the merge                                                                                                                          | `true`  | yes         | GitHub, GitLab                 |
| `write`         | Each other change in the two APIs of Jira                                                                                                                                                              | `true`  | yes         | Jira                           |
| `scrape`        | Read a web page through the service                                                                                                                                                                    | `true`  | no          | Firecrawl                      |
| `usage`         | The credit usage                                                                                                                                                                                       | `true`  | no          | Firecrawl                      |
| `push`          | Each way to write a commit or move a ref                                                                                                                                                               | `false` | yes         | GitHub, GitLab, git, gitolite  |
| `delete`        | Each delete. To remove a label, an assignee, or a reviewer from an issue or a pull request is a change, which needs `labels`, `issues`, or `reviews`. To remove a file is a commit, which needs `push` | `false` | yes         | GitHub, GitLab, Jira, gitolite |
| `approve`       | A review, a merge request, or a deployment                                                                                                                                                             | `false` | yes         | GitHub, GitLab                 |
| `releases`      | Create and change a release, also with a tag that does not exist yet                                                                                                                                   | `false` | yes         | GitHub, GitLab                 |
| `tags`          | Create and change a tag                                                                                                                                                                                | `false` | yes         | GitHub, GitLab                 |
| `webhooks`      | Each request about webhooks, a read included                                                                                                                                                           | `false` | yes         | GitHub, GitLab                 |
| `deploy_keys`   | Each request about deploy keys, a read included                                                                                                                                                        | `false` | yes         | GitHub, GitLab                 |
| `workflows`     | Start a workflow or a pipeline                                                                                                                                                                         | `false` | yes         | GitHub, GitLab                 |
| `tokens`        | Each request about tokens, a read included                                                                                                                                                             | `false` | yes         | GitHub, GitLab, Jira           |
| `create`        | Create a repository on the server                                                                                                                                                                      | `false` | yes         | gitolite                       |
| `fork`          | Fork a repository on the server                                                                                                                                                                        | `false` | yes         | gitolite                       |
| `permissions`   | Change who can use a repository                                                                                                                                                                        | `false` | yes         | gitolite                       |

The actions of the storage file are in [the storage contract](../SPEC-storage/interface-contract.md#configuration-keys), because a storage service has no projects.

A rule of the files `github` and `gitlab` names `POST` for an address only where a `DELETE` there needs the same action, or does not exist. For example, `repository/files/{path}` of GitLab needs `push` for both.

### Changes through GraphQL on GitHub

These entries serve `shipped-files:daily-work-passes-by-default`, `shipped-files:risky-actions-are-refused-by-default`, and `shipped-files:push-covers-every-way-to-change-a-ref`. A row with two actions needs both. Each rule for such a change names the field that holds the project, also a rule that adds a second action.

| Action                       | Changes                                                                                                                                                                         |
| ---------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `issues`                     | `createIssue`, `updateIssue`, `closeIssue`, `reopenIssue`, `pinIssue`, `unpinIssue`, `updateIssueIssueType`, `addSubIssue`, `removeSubIssue`, `addBlockedBy`, `removeBlockedBy` |
| `issues` and `pull_requests` | `lockLockable`, `unlockLockable`, `replaceActorsForAssignable`                                                                                                                  |
| `comments`                   | `addComment`, `updateIssueComment`                                                                                                                                              |
| `labels`                     | `addLabelsToLabelable`, `removeLabelsFromLabelable`                                                                                                                             |
| `reviews`                    | `addPullRequestReview`, `requestReviews`, `requestReviewsByLogin`                                                                                                               |
| `pull_requests`              | `createPullRequest`, `updatePullRequest`, `closePullRequest`, `reopenPullRequest`, `markPullRequestReadyForReview`, `convertPullRequestToDraft`                                 |
| `merge`                      | `mergePullRequest`, `enablePullRequestAutoMerge`, `disablePullRequestAutoMerge`                                                                                                 |
| `push`                       | `createCommitOnBranch`, `createRef`, `updateRef`, `updateRefs`, `mergeBranch`, `createLinkedBranch`, `updatePullRequestBranch`, `revertPullRequest`                             |
| `delete`                     | `deleteIssue`, `deleteIssueComment`                                                                                                                                             |

Some changes name a second repository. A second rule with the same action decides that one, so the change passes only where the configuration lists both. The rule for an optional field matches only where the body holds the name of the field.

| Changes                           | Field of the second repository |
| --------------------------------- | ------------------------------ |
| `addSubIssue`, `removeSubIssue`   | `subIssueId`                   |
| `addBlockedBy`, `removeBlockedBy` | `blockingIssueId`              |
| `closeIssue`                      | `duplicateIssueId`, optional   |
| `createLinkedBranch`              | `repositoryId`, optional       |

These changes are refused with the action `never`, so no setting allows them:

| Changes                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   | Where                             | Why                                                                                      |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------- | ---------------------------------------------------------------------------------------- |
| `createIssue`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | the body holds `parentIssueId`    | It names a second repository. `gh issue create --parent` uses `addSubIssue` in its place |
| `updateIssue`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | the body holds `duplicateIssueId` | It names a second repository inside `stateInput`. The way is `closeIssue`                |
| `addSubIssue`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | the body holds `subIssueUrl`      | An address in place of an id. The way is `subIssueId`                                    |
| `createIssue`, `updateIssue`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              | the body holds `projectV2Ids`     | A project board                                                                          |
| `createIssue`, `updateIssue`, `replaceActorsForAssignable`                                                                                                                                                                                                                                                                                                                                                                                                                                                                | the body holds `agentAssignment`  | It starts an agent of GitHub, also in another repository                                 |
| `addProjectV2DraftIssue`, `addProjectV2ItemById`, `archiveProjectV2Item`, `clearProjectV2ItemFieldValue`, `copyProjectV2`, `createProjectV2`, `createProjectV2Field`, `deleteProjectV2`, `deleteProjectV2Field`, `deleteProjectV2Item`, `linkProjectV2ToRepository`, `linkProjectV2ToTeam`, `markProjectV2AsTemplate`, `unarchiveProjectV2Item`, `unlinkProjectV2FromRepository`, `unlinkProjectV2FromTeam`, `unmarkProjectV2AsTemplate`, `updateProjectV2`, `updateProjectV2DraftIssue`, `updateProjectV2ItemFieldValue` | always                            | A project board                                                                          |

For each row but the last, the reason names the field to leave out. It also says that a text that only quotes this name is refused too, and that the same text passes through REST, for example with `gh api repos/<owner>/<repo>/issues`.

A project board belongs to a user or an organization and to no repository, so a list of repositories cannot decide it. The last row covers `gh project`, and the option `--project` of `gh issue create` and `gh pr create`, which first creates the issue or the pull request. The reason of this rule is: `a project board belongs to no repository, so no setting opens it. Only the board did not change. If this command also creates an issue or a pull request, that one exists already, so do not create it again`.

The field `projectIds` has no rule. It names only the classic boards, which GitHub ended on github.com in 2024 and removed from GitHub Enterprise Server in version 3.17, and a rule on its name stops `gh issue create --label`, which sends the field empty.

For a pull request, only the target repository counts, through GraphQL and through REST. Its branch can stand in a repository that the configuration does not list, because the request only reads that branch. The user documentation states this risk: a session that can open a pull request in a listed repository can possibly bring in a branch of another repository that the credential reaches. The way out is to give the credential access only to the repositories that agents need.

The user documentation names the two kinds of change that the file does not open, which are those of a board and `transferIssue`, which moves an issue to a second repository. The way is the user's own copy of the file. There, the rule of the boards gets the action `read`, or a new rule with this action names `transferIssue`. Each such change then passes, on every board and every repository that the credential reaches.

An issue or a pull request can have an agent of GitHub as its assignee, which can push to a branch. So a request that holds the login `copilot-swe-agent` also needs `push`, where it is the change `replaceActorsForAssignable`, or a REST request that creates or changes an issue or its assignees. This covers `--add-assignee @copilot` of `gh issue edit`. A REST request for an issue whose text only quotes that login needs `push` too, and `gh issue create` passes with this text. The user documentation states one risk. A client that names this agent by its id starts it with no `push`, because the gateway sees only the id. The way out is to leave that agent disabled in the repository.

### Addresses of GitHub and GitLab

These entries serve `shipped-files:risky-actions-are-refused-by-default` and `services:writes-need-a-listed-project`. They name the REST addresses with a decision that the name of the address does not show. Where a row says "no rule", `gateway:unmatched-request-is-refused` refuses each write there.

| Service | Address or field                                                                        | Decision                                                                                                                                                |
| ------- | --------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- |
| GitHub  | `pending_deployments`, `deployment_protection_rule`                                     | `approve`                                                                                                                                               |
| GitHub  | `actions/runs/{id}/approve`                                                             | `workflows`                                                                                                                                             |
| GitHub  | `issues/{number}/suggestions/{id}/approve`, `merge-async`                               | no rule                                                                                                                                                 |
| GitHub  | the addresses that take `sub_issue_id`, `relates_to`, or, at `blocked_by`, `issue_id`   | no rule, because a number names a second repository. The way is the change through GraphQL                                                              |
| GitHub  | `parent_issue_id` or `duplicate_issue_id` in a request that creates or changes an issue | `never`, for the same reason. The reason names the field to leave out, and the change through GraphQL to use after it, `addSubIssue` or `closeIssue`    |
| GitLab  | `move`, `clone`, `links`, `blocks`                                                      | no rule, because they name a second project                                                                                                             |
| GitLab  | `labels` of a project                                                                   | no rule for `POST`, because a `DELETE` there deletes a label that the body names. The action `labels` covers the labels of an issue and a merge request |
| GitLab  | `merge_requests/{iid}/context_commits`                                                  | no rule                                                                                                                                                 |
| GitLab  | `target_project_id` of a new merge request                                              | its project is a second project of the request, so the configuration must list both                                                                     |

The rules for `target_project_id`, `parent_issue_id`, and `duplicate_issue_id` find the field with `body_unless` and an empty `values`, so a text that only quotes the name passes. Where `target_project_id` stands in the query, or more than one time, also in another spelling, the gateway refuses the request, and the reason says to send the field one time in the body. Where it stands in the body with no id, the gateway refuses the request too, by `gateway:body-can-name-the-project`. A request without the field needs only its own project in the list.

The user documentation says that a merge request from a fork needs the fork and the target in the list. It also says that a merge on GitLab can remove the source branch in a fork that is not listed, where the credential can write there.

### Addresses of Firecrawl

These entries serve `shipped-files:forges-and-services-are-shipped`. The file `firecrawl` has rules for these addresses only, so `gateway:unmatched-request-is-refused` refuses each other one.

| Address       | Methods | Action   |
| ------------- | ------- | -------- |
| `/v2/scrape`  | `POST`  | `scrape` |
| `/v2/team/**` | `GET`   | `usage`  |

### Addresses of Jira

These entries serve `shipped-files:forges-and-services-are-shipped`. The file `jira` has rules for these addresses only, so `gateway:unmatched-request-is-refused` refuses each other one, a read included.

| Address                 | Methods  | Holds                                                                     |
| ----------------------- | -------- | ------------------------------------------------------------------------- |
| `/rest/api/2/**`        | each one | The platform API                                                          |
| `/rest/agile/1.0/**`    | each one | The boards and the sprints                                                |
| `/rest/api/1.0/render`  | `POST`   | The preview of wiki text. It counts as `read`, because Jira saves nothing |
| `/secure/attachment/**` | `GET`    | The content of an attachment                                              |
| `/rest/pat/**`          | each one | The tokens. Only the action `tokens` decides it                           |

The user documentation says that a Jira with other addresses, such as `/rest/api/3/`, needs the user's own copy of the file.

A change of a board or a sprint names no project, so `services:writes-need-a-listed-project` refuses it, and no setting opens it. The user documentation says this and names a way: the user's own copy of the file, in which the rules of these addresses have the action `read`. Each such change then passes, also one that touches an issue of a project that the configuration does not list.

### Commands in a GitLab text

These entries serve `shipped-files:gitlab-commands-count-as-actions`. They match each request that creates or changes an issue, a merge request, a comment, a discussion, or a draft comment, also a comment on a commit.

| Command                            | Action                                                          |
| ---------------------------------- | --------------------------------------------------------------- |
| `/approve`, `/submit_review`       | `approve`                                                       |
| `/tag`                             | `tags`                                                          |
| `/run_pipeline`                    | `workflows`                                                     |
| `/rebase`, `/create_merge_request` | `push`                                                          |
| `/merge`                           | `merge`                                                         |
| `/move`, `/clone`                  | `never`, because the target can be a project that is not listed |

`/submit_review` counts with each parameter, also where the review does not approve.

## Tool files

These files serve `shipped-files:starting-set-of-tools`.

| Name        | Kind          |
| ----------- | ------------- |
| `direnv`    | `tool`        |
| `nix`       | `tool`        |
| `uv`        | `tool`        |
| `cargo`     | `tool`        |
| `prek`      | `tool`        |
| `just`      | `tool`        |
| `git-annex` | `large-files` |
| `dvc`       | `large-files` |
| `rclone`    | `large-files` |

The file `git-annex` sets two git settings of the session. `annex.security.allowed-ip-addresses` is `127.0.0.2 127.0.0.3`, because git-annex refuses a local server without it. `annex.cachecreds` is `false`, so git-annex stores no login in the clone. The user documentation says that git-annex in the shell of the user refuses the local address until the user sets the first one there. It says that `git annex initremote` and `git annex enableremote` fail in a session, because `.git/config` is read-only, so the user runs them outside. It also says that git-annex makes the `.git` of a linked worktree a symbolic link, so a session in the worktree cannot write the git folder by itself, and a session in the main checkout cannot write the worktree. A line of `jail.write` that names the main checkout opens the first one, and a line that names the worktree opens the second one.

git-annex on the host keeps the logins of its remotes in `.git/annex/creds`, and a session can read them there. The user documentation says so, and names two ways out. The better one is to store no login in the repository: the user sets `annex.cachecreds` to `false`, deletes the stored files, and gives the login in variables that `jail.remove_env` lists, or uses a storage service of agents-bunker. The other one is the line `!**/.git/annex/creds/` under `jail.show`, with its limits. Each start then searches for such folders. A folder that comes during a session is open until the next one. The line covers a linked worktree whose main checkout is in a projects folder. It does not cover a submodule or a bare repository, which needs a line with the path of its folder. No line closes a login that a remote with `embedcreds=yes` keeps in the branch `git-annex`. Each session and each person with the repository can read such a login, unless it is encrypted to a GPG key.

While git-annex on the host runs, its open SSH connections have their sockets in `.git/annex/ssh`. A session that sees the folder can use such a connection to run commands on that server, also in a project that it can only read. A command of git-annex closes its connections at its end, but the assistant of git-annex can hold one open for as long as it runs. The user documentation says so, and names two ways out. The first is `git config --global annex.sshcaching false` on the host, which disables the cache of these connections. The price is that git-annex makes more connections, is slower, and can ask for a password more than once. A command or an assistant that already runs keeps its socket, so the user starts it again after the change. A value in the `.git/config` of a repository wins over this setting. The second is the line `!**/.git/annex/ssh/` under `jail.show`, with the same limits as the line for `creds`. So a folder that git-annex makes after the start of a session stays open until the next one. The setting has no such gap, so it stands first. The use of such a connection and the effect of the setting are not measured.

The user documentation says that a session reads a password in `.dvc/config.local` of a project and in `/etc/xdg/dvc/config`. It says that the lines `!**/.dvc/config.local` and `!/etc/xdg/dvc/config` of `jail.show` hide these files with each other setting in them, with the limits of a hidden file, and that a storage service of agents-bunker needs no secret there.

The files `uv`, `cargo`, `prek`, and `nix` give the sessions folders of their own below `$XDG_CACHE_HOME/agents-bunker/`, which stay for the next session. The folders of the host are read-only where a session needs them.

| File    | Variables of the sessions     | Read-only from the host                                 |
| ------- | ----------------------------- | ------------------------------------------------------- |
| `uv`    | `UV_CACHE_DIR`, `UV_TOOL_DIR` | `~/.local/share/uv/python`, the interpreters            |
| `cargo` | `CARGO_HOME`                  | `~/.cargo/bin`, `~/.cargo/config.toml`, and `~/.rustup` |
| `prek`  | `PREK_HOME`                   | none                                                    |
| `nix`   | `NIX_CACHE_HOME`              | `$XDG_CONFIG_HOME/nix/nix.conf`                         |

A session uses the interpreters of uv from the host and installs none, because the environment of a project keeps the place of its interpreter. The file sets `UV_PYTHON_DOWNLOADS` to `never`, so uv says at once that one is missing. The user documentation names the step on the host, `uv python install <version>`, one time for all projects. The file never shows the whole folder `~/.local/share/uv`, because uv keeps its logins there as plain text. The cache of Nix holds results of earlier evaluations, and a changed one can possibly lead the host to another build. cargo reads `~/.cargo/config.toml` for each project below the home folder. The user documentation names the cost, which is a second download and more disk space, because each of these tools uses one cache only.

The sessions of all projects share these caches. So a package that one session changed there can reach the environment of another project, which the user then starts on the host. The user documentation states this risk and its way out, which is that the user lets the host build its own environment.

The file `nix` shows only `nix.conf`, and no other file of that folder. A token under `access-tokens` in it is visible in the jail. The user documentation says to keep tokens in a file of their own, which `nix.conf` names with `!include`, because Nix goes on where that file is missing. It also names `doctor.credential_paths` for that file. The jail shows `/etc`, so a session can also read `/etc/nix/netrc` and a file with a token that `/etc/nix/nix.conf` names, where the user can read them. The user documentation says to hide such a file with a `!` line of `jail.show`, or to give it a mode that the user cannot read. A token that a user wrote into `~/.cargo/config.toml` is visible too. `cargo login` on the host keeps it in a file that the jail does not show, and in a session it writes to `CARGO_HOME`, which each session reads.

A session has the rights of the user at the Nix daemon, because `nix` in a session needs its socket. A user in `trusted-users` of `nix.conf` is as good as root there, and so is each session of this user. The user documentation says so, and that the way out is to take the user out of that list, also a group of the user there. This comes from the manual of Nix and is not measured.

On the host, uv can put a hard link to its cache into the environment of a project, where the file system cannot clone a file. A session that changes such a file then changes the cache of the host too. The user documentation names this limit, and `UV_LINK_MODE=copy` in the shell of the user as the way out.

With the file `direnv`, the sessions have a cache of their own for the layouts of direnv. It stays for the next session, and it is apart from the cache of the host. The file does this with its own fields, and the direnv of the user stays as it is. The user documentation says what counts in a session. The `direnv.toml` of the user does not count, because the sessions have settings of direnv of their own. The file `~/.direnvrc`, the older place, does not load. The user moves it to the settings folder of direnv, where the `direnvrc` and the `lib/*.sh` files load. An `.envrc` that defines the function `direnv_layout_dir` itself wins, so the project keeps its layout where that function says. A variable with this name has no effect. In a session, direnv trusts each `.envrc` that the session can see, also one that the user never allowed or refused on the host, and one in a folder above the project. Such a file gets the variables of the session and can do there what each command can do. These facts come from a measurement with direnv 2.38.2.

## The credential list

The file `checks/credentials` serves `doctor:jail-shows-no-secret`. It lists the keys of SSH and GPG, the password stores, the key and the decrypted files of common secret managers, such as sops, the logins of the cloud tools, of the container registries, of the package registries, such as cargo and uv, and of rclone, the login files `~/.git-credentials`, `$XDG_CONFIG_HOME/git/credentials`, and `~/.netrc`, the token folder of agents-bunker, the state of Syncthing in `$XDG_STATE_HOME/syncthing`, the logins of each shipped agent and tool, the client logins of each shipped service, and the sockets of the desktop, the key agents, `git credential-cache` at `$XDG_CACHE_HOME/git/credential/socket` and `~/.git-credential-cache/socket`, the password stores, the container engines, Incus at `/var/lib/incus/unix.socket`, LXD at `/var/lib/lxd/unix.socket` and `/var/snap/lxd/common/lxd/unix.socket`, the systemd user manager, the session bus, and each program that starts commands for a client, such as a terminal or a browser tool. Each entry is a default path, and the program searches for no other path.

## Agent files

The names `claude`, `codex`, `pi`, and `opencode` serve `shipped-files:four-agents-are-shipped`.

The file `opencode` names both `opencode.db` and `auth.json` under `login.files`, with the reason. OpenCode copies the logins of the second file into the first, so hiding only one of them protects nothing. It names the path `$XDG_DATA_HOME/opencode` under `session.folders`, so both files are those of the sessions. It hides `$XDG_CONFIG_HOME/opencode/` and shows parts of it. A session reads `opencode.json`, `opencode.jsonc`, `cli.json`, `AGENTS.md`, `agents`, `commands`, `skills`, and `plugins` there and cannot change them, and a key in these files is visible in the jail. The `service.json` there comes from `session_files` and holds `disabled`, so each start has a private server. The user documentation says that an own entry for this file must hold `disabled` too, because OpenCode in a session otherwise starts a shared server that can go on after the session. A command that runs `opencode service start` still starts a shared one. The user documentation says to run `opencode service stop` before the session ends, because the server otherwise goes on and keeps the port, and an OpenCode on the host then starts no server. After the session, the user ends the process that the message of `opencode service start` names, or sets another port on the host. No login leaves the session this way. Under `hidden_folders`, it names `$XDG_DATA_HOME/opencode`, `$XDG_STATE_HOME/opencode`, and `$XDG_CONFIG_HOME/opencode`. So no session sees the logins of OpenCode or a `service.json` of the host. The state folder and the cache of OpenCode are private. No measurement covers this form yet, so a test in the jail proves it before the file ships.

The file `codex` names `CODEX_HOME` under `session.folders`, and the file `pi` names `PI_CODING_AGENT_DIR` there. Under `login.files`, each one names two files in that folder, with the reason: `auth.json`, and the logins of MCP servers, which are `.credentials.json` for Codex and `mcp-auth.json` for pi. The second file is missing until such a login exists. Under `hidden_folders`, they name `~/.codex` and `~/.pi` of the host. So no session sees either one as a whole, also where the caller names it in the variable. The user documentation names two ways for such a caller. The first is another folder in the variable, which a line opens. The second is an own copy of the file `codex` with only `~/.codex/app-server-control` under `hidden_folders`, or of the file `pi` with no such field. The copy no longer hides the login of the host from a session of another agent, where a line opens the folder or the folder stands in a project. The user documentation says to put the line for such a folder into the own agent file `codex`, with `extends = "codex"`, and not under `jail.write`, because each session of another agent and each plain command otherwise stops at the login there. The same holds for `pi`. It says that a session of each other agent sees that login where `agents` lists the agent, and that the folder belongs outside each repository. The file `codex` hides `app-server-control` in the folder of the sessions, so no session reaches a server that another one started. Where the caller names another folder of the host in `CODEX_HOME` or `PI_CODING_AGENT_DIR`, each session hides the login files there too, as for `CLAUDE_CONFIG_DIR`. A session of Codex or pi uses that folder and shows its login only where a line opens the folder, and in each other case the start stops, by `agents:sessions-have-a-folder-of-their-own`. The user documentation says that a session of another agent sees the other files of the folder of the caller, and for Codex the socket of the server, if the user opened a folder above, or the folder stands in a project. It names two ways out: to open no folder above it, or an agent file that names the place. The user documentation says that a caller who gives pi the option `--agent-dir` picks the folder, and that the jail still shows only the opened folders.

The file `codex` shows the skill folder of the user, `~/.agents/skills`, read-only. The user documentation says that a skill with scripts belongs there. In the folder of the sessions, Codex lists a skill, also one of a plugin, but no command can read its files or run its scripts, and nothing opens that folder again.

The file `claude` hides the state folder of Claude Code with a `!` line and shows parts of it, so a tool file opens no other part there, but a line of the configuration that names it does. The user documentation says that a line for the whole folder, or for one above it, opens nothing more there than the file `claude` opens. It says that an own file that extends `claude` opens one more place there with one line of `write`, such as `$CLAUDE_CONFIG_DIR/sessions/`, and that this line belongs in `agents/claude.toml` with `extends = "claude"`, so that it counts at each start of `claude`. It warns to name no place there from which the host runs commands, such as `settings.json` or `hooks/`, because a session can then change what the host runs. All of this holds in the same way for the folder that `CLAUDE_CONFIG_DIR` names. A session reads `settings.json`, `CLAUDE.md`, `skills`, `agents`, `commands`, `rules`, `output-styles`, `hooks`, `statusline-command.sh`, and `statusline.sh`, and cannot change them. The same holds in `plugins` for `cache`, `marketplaces`, `known_marketplaces.json`, and `installed_plugins.json`, and the file shows nothing else there. The lines `!~/.claude/plugins/**/.git/` and `!$CLAUDE_CONFIG_DIR/plugins/**/.git/` of its `show` hide each `.git` folder there, because the address of a remote in it can hold a token. It keeps `projects`, `plans`, `tasks`, and `history.jsonl`, so conversations, memory, plans, and tasks stay for the next session. It has its own `.claude.json`, and it does not see `file-history`. Under `hidden_folders`, the file names the two places for the logins of a Console account, `$XDG_CONFIG_HOME/anthropic/credentials` and `$ANTHROPIC_CONFIG_DIR/credentials`. Where that variable is unset, the second one adds nothing. The user documentation says that this login does not reach a session, and that such a login made in a session is gone at its end. It names the way out, an API key in the variable `ANTHROPIC_API_KEY` of the caller, which each command of the session can read. With this key, Claude Code asks at each start in the terminal if it can use the key, because each session has a new `.claude.json`. An own agent file with the approval in `session_files` stops the question. The user documentation shows the full content of this entry for `.claude.json`, `{ "hasCompletedOnboarding": true, "customApiKeyResponses": { "approved": ["<last 20 characters of the key>"] }, "projects": { "{main_checkout}": { "hasTrustDialogAccepted": true } } }`. It says to change the approval at each new key. It warns that the agent file then holds a part of a secret, so it does not belong in a public repository. The message on a missing login also comes at a start with this key, and the user can ignore it. With a Claude subscription, the ways out are also a login with that account in a session, or a login token, by `tokens:agent-login-has-a-source`. The file names `claude setup-token` under `login.token_step`. The user documentation says that such a token ends after one year, that the warning of Claude Code before the end covers only a normal login, and that a session with a token has no Remote Control and no connectors of claude.ai. The file `claude` names `CLAUDE_SECURESTORAGE_CONFIG_DIR` under `session.folders`. So all its sessions share one folder that holds only logins, and this is the default. Under `login.files`, it names `.credentials.json` in that folder, with the reason `Claude Code renews its login there, so all sessions share one login, apart from the one on the host. The settings are still those of the host.` It also names there `.credentials.json` in `~/.claude` and in the folder that `CLAUDE_CONFIG_DIR` names. Both stay hidden, because the reason does not cover them. With no token, Claude Code asks for a login in the first session, and each later one uses it. The user documentation states what follows:

- The end of a session with SIGKILL, or a loss of power, can lose this login for all sessions, if Claude Code renews it at that moment. The next start can then fail for about one minute, and after that, Claude Code asks for a login. After one new login, each open session goes on with no restart.
- Without the sandbox of Claude Code, each command in a session can read and change the browser login, by `agents:needed-login-is-an-accepted-risk`. In Claude Code, `/status` shows the account. There are two ways out. A login token avoids a login file, so its session has no such shared folder. The other way is the sandbox, which the setup skill offers. The maker says that it is no security boundary.
- A hook, a local MCP server, and each other program that the settings or a plugin of Claude Code name, such as the status line, can possibly read and change the login, also with the sandbox.
- Where `agents` holds `claude`, each command in a session of another agent can read the login, except where Claude Code gets a token.
- The maker does not document the variable, so a new version can ignore it, and Claude Code then asks for a login in each session.
- The shared folder can possibly also hold the logins of MCP servers and the secret options of plugins that a session made. They then stay for each later session of every project, but a session with a token does not find them. On the host, the login of an MCP server is in the login file of Claude Code, so it stays hidden with that file.
- Sessions with another `CLAUDE_CONFIG_DIR` use the same login. For a second account, use an own agent file with a folder of its own.
- An agent file that extends `claude` uses the same login. For a program that keeps logins of its own, an own agent file names the folder of such a login under `session.folders`. All sessions with that folder share its login, and no other session sees it.

For the rest of the file `claude`, the user documentation states what follows:

- A session can read and change the conversations and the memory of all projects, and a conversation can hold a secret. A later session, also one on the host, reads what this one wrote. A resumed conversation also restores its scheduled prompts, which Claude Code then answers with no new word of the user.
- A key under `env` in `settings.json` is visible in the jail, and so is a plugin option there that its author did not mark as sensitive.
- A session does not see the data that a plugin saved on the host, and what a plugin saves in a session is gone at its end. The line `~/.claude/plugins/data/` under `jail.show` lets each session read that data, and under `jail.write` it also keeps what a session writes. A user who set `CLAUDE_CONFIG_DIR` writes that folder in place of `~/.claude`. A plugin on the host can then start a command that a session put there.
- By default, two sessions of Claude Code in two jails do not reach each other. Their sockets are in `$XDG_RUNTIME_DIR/cc-socks/`, and `$XDG_RUNTIME_DIR` is private. A user whose sessions send messages opens two folders under `jail.write`, `$XDG_RUNTIME_DIR/cc-socks/` and `~/.claude/sessions/`. A user who set `CLAUDE_CONFIG_DIR` writes that folder in place of `~/.claude`. `agents-bunker setup` creates both folders, and by `setup:gateway-starts-with-the-session`, the program creates the first one again at each login. The two lines count for the sessions of all projects. The price is that each session with both lines can steer each other one. It can also steer each session of Claude Code outside a jail that uses the same folders. Such a session has no jail, so a message can lead it to run a command on the host, as far as its own permissions allow.
- A token in the address or in the headers of a marketplace is visible in each session, because `settings.json` and `known_marketplaces.json` hold it. Where `~/.claude`, the folder that `CLAUDE_CONFIG_DIR` names, `plugins`, or `marketplaces` is a link, the `.git/config` of a marketplace can show it too, because a line with a wildcard follows no link. The way out is an address with no token, and a credential helper of git.
- A session does not keep a new theme or a new setting, and does not have the MCP servers of the user.
- When the host replaces one of these files, the next session shows the new one.
- A script that `settings.json` names runs only where the jail shows its file. A script in a place that the jail does not show needs a line under `jail.show`. Without that line, the hook stops nothing in a session.

## The sandbox of Claude Code

These settings serve `skills:setup-skill-checks-the-agents`. The file `claude` sets none of them, so the sandbox is off unless the user accepts the step of the setup skill.

| Setting of Claude Code                | Value                                                                                                       |
| ------------------------------------- | ----------------------------------------------------------------------------------------------------------- |
| `sandbox.enabled`                     | `true`                                                                                                      |
| `sandbox.failIfUnavailable`           | `true`, so where the sandbox cannot start, Claude Code does not start, or it refuses each sandboxed command |
| `sandbox.allowUnsandboxedCommands`    | `false`                                                                                                     |
| `permissions.deny`                    | two rules, `Read(<path>)` and `Edit(<path>)`, with the path of the shared login folder                      |
| `sandbox.filesystem.allowWrite`       | the home folder. A cache outside the home folder needs its own line                                         |
| `sandbox.network.allowedDomains`      | `*`                                                                                                         |
| `sandbox.network.allowAllUnixSockets` | `true`, because `gh` needs its socket                                                                       |

The step writes the agent file `agents/claude.toml` of the user, with `extends = "claude"`, so the settings count at each start of `claude` with no `--profile` and no other `--settings`. Its `args` hold `--settings` and the settings as one JSON text. The path in both rules is `/{$CLAUDE_SECURESTORAGE_CONFIG_DIR}`, so it starts with two slashes, which these rules need for an absolute path. With one slash, they do nothing and give no warning. The step never writes `~/.claude/settings.json`, because Claude Code on the host reads that file too. The user documentation says that a second `--settings`, in the start or in another agent file, removes this protection with no message, and that own settings belong in `~/.claude/settings.json`. Where a tool or a wrapper of the user passes a `--settings` of its own, the settings of this step go there, and they then count also where it starts Claude Code on the host. Both rules then hold the real path of the login folder, with each link resolved and with two slashes, because the program fills in the variable only in an agent file.

The step adds no entry under `sandbox.excludedCommands`, because such a command, and each program that it starts, can read and change the login. The user documentation says so. It says that a command that the user types after `!` runs outside the sandbox and can read and change the login too. It also says that the maker does not document the value `*`, so an update of Claude Code can break it. It says that `glab` does not work in the commands of Claude Code with this step, and that other Go programs that reach the gateway by its address, such as `jira` and `rclone`, possibly do not work either.

## The check of the shared login

This check serves `shipped-files:four-agents-are-shipped`. It is done by hand, one time before the first release, with a real login of Claude Code and no `logins.claude`. It costs a few short prompts.

1. Start `agents-bunker run -- claude`, and log in once in the browser.
2. Start two more sessions. Neither one asks for a login.
3. Leave all three sessions open for one workday and one night, with a sleep of the computer in between.
4. The next morning, send one short prompt in each session. None asks for a login.
5. Run `agents-bunker run -- claude auth status --text`, and write down the end date of the login.

If a session asks for a login, write down the time, the exact message, and what the other two sessions show. Do this before the next login, because a new login hides the cause.

For each new version of Claude Code that the project adopts, the test in the real jail makes sure again that the variable of the login folder works.

Nobody measured whether Claude Code ends a renewal of its login after the stop signal. The test in the real jail shows it before the first release.

## Facts about uv, cargo, and Nix

These facts serve `shipped-files:starting-set-of-tools`. The first two come from measurements with uv 0.14.0 on Linux 7.3.10, and the others come from the public documentation.

- With the cache and the project on one mount, uv clones a file into an environment on btrfs. On tmpfs, it makes a hard link, and a change in the environment reaches the cache.
- With the cache and the project on two bind mounts, as in the jail, each file of an environment is a copy or a clone. Only the link mode `symlink` leads into the cache, and it is never the default.
- uv writes its logins to `~/.local/share/uv/credentials/credentials.toml`.
- An environment of uv keeps the place of its interpreter, also after a change of `UV_PYTHON_INSTALL_DIR`.
- `access-tokens` in `nix.conf` holds tokens as plain text. A missing file is an error for `include` in `nix.conf`, and no error for `!include`. `netrc-file` holds logins too, and its default is `/etc/nix/netrc`.
- `cargo login` writes a token to `credentials.toml` in `CARGO_HOME`, as plain text. By its documentation, a token belongs only there.
- cargo reads `.cargo/config.toml` in the current folder and in each folder above it, and then `config.toml` in `CARGO_HOME`. The file can name programs that cargo starts, such as `build.rustc-wrapper`.

## Facts about gh

These facts serve `shipped-files:gh-works-inside-a-clone`. They come from measurements with `gh` 2.108.0, because its public help does not state them.

- `gh` finds the repository of the current folder from the address of a git remote. It reads the address that git gives after each `insteadOf` setting.
- `gh` compares `GH_HOST` with the host of that address without a port. With a port in `GH_HOST`, it finds no repository in any clone.
- `GH_REPO` in the form `<host>:<port>/<owner>/<repo>` works with a port. It names one repository, the same in every folder.
- With the configuration key `http_unix_socket`, `gh` sends each API request as plain HTTP through that Unix socket, also where the address is `https`. The file `github` puts this key into `config.yml`, because `gh` takes it from no other file, and `gh` keeps its aliases there too. The request keeps the host `api.github.com`. With a remote on `github.com` and no `insteadOf` setting for it, `gh` uses the repository of the current clone.
- With one host with no port in `GH_HOST`, and with `http_unix_socket`, `gh` uses the repository of the current clone where `insteadOf` gives an address on that host. This holds for `https`, `ssh`, and short SSH remotes. `gh repo clone` needs an `insteadOf` entry for the `https` address of that host too. With `127.0.0.3` as that host, `gh` found the right repository in an `https` clone and in an `ssh` clone, and `git fetch`, `git clone`, and `gh repo clone` worked.
- A host without a port matches each service on that host. With one address for both forges, `gh` in a clone of GitLab acted on the GitHub repository of the same name.
- The input of a GraphQL change names its object by an id. The field is `repositoryId`, `issueId`, `pullRequestId`, `subjectId`, `labelableId`, `assignableId`, `lockableId`, or `id`. `updateRef` has `refId`, and `createCommitOnBranch` has `branch` with an id or the name of the repository. `gh` sends the input in the variable `input`, and for `disablePullRequestAutoMerge` it sends the id in the variable `prID`. This comes from the public schema and the public source of gh 2.108.0.
- `gh` sends REST requests to `/api/v3/` and GraphQL requests to `/api/graphql` of the host in `GH_HOST`. Absolute addresses arrive on the socket with the host `api.github.com` or `uploads.github.com` and without `/api/v3`. A redirect to a storage host arrives there too.
- `gh` sends the token of `GH_ENTERPRISE_TOKEN`. Without a value in `GH_TOKEN`, it also starts `dbus-launch`.
- When a download breaks, `gh release download` exits with 1 and leaves a partial file.

## Facts about glab

These facts serve `shipped-files:forges-and-services-are-shipped` and `answers:next-page-stays-local`. They come from a measurement with `glab` 1.140.0.

- `glab` uses plain HTTP with `GITLAB_HOST` as host and port and with `GLAB_API_PROTOCOL=http`. An `http://` start in `GITLAB_HOST` does not replace the second variable.
- `glab api --paginate` follows the absolute address in the `Link` header.
- The download of a release file uses an absolute address from the body of an answer, so it goes past the gateway, with no token. `glab api` with the path of the file works.

## Facts about Firecrawl

These facts serve `shipped-files:forges-and-services-are-shipped`. They come from a measurement with the Node SDK 4.61.0, the command-line program 1.32.0, the MCP server 3.47.0, and the Python SDK 4.63.0.

- The first three take an `http` address from `FIRECRAWL_API_URL`.
- The Python SDK ignores that variable. It uses the gateway only where the code gives `api_url`.

## Facts about jira-cli

These facts serve `shipped-files:forges-and-services-are-shipped`. They come from a measurement with `jira` 1.7.0.

- Without a configuration file, `jira` stops with exit code 1. `JIRA_CONFIG_FILE` names the file.
- With `installation: Local`, `jira` sends its requests to `/rest/api/2/`. With each other value, such as `local` or `Cloud`, or with no value, it sends them to `/rest/api/3/`.
- `jira` reads the token from `JIRA_API_TOKEN`. With `auth_type: bearer`, it sends the token as `Authorization: Bearer <token>`.

## Facts about DVC

These facts serve `shipped-files:starting-set-of-tools` and `tools:large-files-tool-is-per-project`. They come from a measurement with DVC 3.67.1.

- An address `webdav://<host>:<port>` uses plain HTTP. With an address `http://`, DVC does not send `user` and `password` in a form that a WebDAV server accepts.
- The folder that the address names must exist, because DVC does not create it. The root of the server works.
- A remote in the global configuration of DVC works with no change in the project.
- DVC reads neither the address nor the login of a remote from a variable. They stand in the remote that the user adds.
- DVC writes to `/var/tmp/dvc` and stops when it cannot. With `DVC_SITE_CACHE_DIR` set to a writable folder, it works.
- By the public documentation, the global configuration is `$XDG_CONFIG_HOME/dvc/config`, or stands in the folder that `DVC_GLOBAL_CONFIG_DIR` names. The one of the system is `/etc/xdg/dvc/config`, or stands in the folder that `DVC_SYSTEM_CONFIG_DIR` names. Where `XDG_CONFIG_DIRS` is set, its first folder counts in place of `/etc/xdg`. A remote in each of them can hold a password.
- By the public documentation, DVC keeps the login of a remote on Google Drive in `~/.cache/pydrive2fs/<client id>/default.json`. The remote can name another file with `profile` or `gdrive_user_credentials_file`.
