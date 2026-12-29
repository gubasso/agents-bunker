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

The file `github` has the local host `localhost`, a socket for `gh`, and `follow_redirects`. No other shipped file uses `localhost`.

The local address of `github` takes the REST requests of the API below `/api/v3/` and its GraphQL requests at `/api/graphql`.

### Actions

The defaults serve `shipped-files:daily-work-passes-by-default` and `shipped-files:risky-actions-are-refused-by-default`.

An action with "yes" in the column "Listed only" never passes on a project that the configuration does not list.

| Action          | Covers                                          | Default | Listed only | Services                       |
| --------------- | ----------------------------------------------- | ------- | ----------- | ------------------------------ |
| `read`          | Each read, a clone, and a fetch                 | `true`  | no          | each one except Firecrawl      |
| `issues`        | Create and change an issue                      | `true`  | yes         | GitHub, GitLab, Jira           |
| `comments`      | Comments, reactions, and discussion notes       | `true`  | yes         | GitHub, GitLab, Jira           |
| `labels`        | Labels of an issue and a pull request           | `true`  | yes         | GitHub, GitLab, Jira           |
| `reviews`       | Reviewers, and a review that does not approve   | `true`  | yes         | GitHub, GitLab                 |
| `pull_requests` | Create and change a pull request                | `true`  | yes         | GitHub, GitLab                 |
| `merge`         | Merge a pull request                            | `true`  | yes         | GitHub, GitLab                 |
| `write`         | Each other change in the two APIs of Jira       | `true`  | yes         | Jira                           |
| `scrape`        | Read a web page through the service             | `true`  | no          | Firecrawl                      |
| `usage`         | The credit usage                                | `true`  | no          | Firecrawl                      |
| `push`          | Each way to write a commit or move a ref        | `false` | yes         | GitHub, GitLab, git, gitolite  |
| `delete`        | Each delete                                     | `false` | yes         | GitHub, GitLab, Jira, gitolite |
| `approve`       | A review, a merge request, or a deployment      | `false` | yes         | GitHub, GitLab                 |
| `releases`      | Create and change a release                     | `false` | yes         | GitHub, GitLab                 |
| `tags`          | Create and change a tag                         | `false` | yes         | GitHub, GitLab                 |
| `webhooks`      | Each request about webhooks, a read included    | `false` | yes         | GitHub, GitLab                 |
| `deploy_keys`   | Each request about deploy keys, a read included | `false` | yes         | GitHub, GitLab                 |
| `workflows`     | Start a workflow or a pipeline                  | `false` | yes         | GitHub, GitLab                 |
| `tokens`        | Each request about tokens, a read included      | `false` | yes         | GitHub, GitLab, Jira           |
| `create`        | Create a repository on the server               | `false` | yes         | gitolite                       |
| `fork`          | Fork a repository on the server                 | `false` | yes         | gitolite                       |
| `permissions`   | Change who can use a repository                 | `false` | yes         | gitolite                       |

The actions of the storage file are in [the storage contract](../SPEC-storage/interface-contract.md#configuration-keys), because a storage service has no projects.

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

| Name        | Kind          | Detection                               |
| ----------- | ------------- | --------------------------------------- |
| `direnv`    | `tool`        | `.envrc`                                |
| `nix`       | `tool`        | `flake.nix`, `shell.nix`, `default.nix` |
| `uv`        | `tool`        | `uv.lock`                               |
| `cargo`     | `tool`        | `Cargo.toml`                            |
| `prek`      | `tool`        | `.pre-commit-config.yaml`, `prek.toml`  |
| `just`      | `tool`        | `justfile`, `Justfile`, `.justfile`     |
| `git-annex` | `large-files` | the branch `git-annex`                  |
| `dvc`       | `large-files` | `.dvc/`                                 |
| `rclone`    | `large-files` | none                                    |

The file `git-annex` sets two git settings of the session. `annex.security.allowed-ip-addresses` is `127.0.0.1`, because git-annex refuses a local server without it. `annex.cachecreds` is `false`, so git-annex stores no login in the clone. The user documentation says that git-annex in the shell of the user refuses the local address until the user sets the first one there.

With the file `direnv`, the sessions have a cache of their own for the layouts of direnv. It stays for the next session, and it is apart from the cache of the host. The file does this with its own fields, and the direnv of the user stays as it is.

## The credential list

The file `checks/credentials` serves `doctor:jail-shows-no-secret`. It lists the keys of SSH and GPG, the password stores, the key and the decrypted files of common secret managers, such as sops, the logins of the cloud tools, of the container registries, of the package registries, such as cargo, and of rclone, the login files `~/.git-credentials`, `$XDG_CONFIG_HOME/git/credentials`, and `~/.netrc`, the token folder of agents-bunker, the state of Syncthing in `$XDG_STATE_HOME/syncthing`, the logins of each shipped agent and tool, the client logins of each shipped service, and the sockets of the desktop, the key agents, the password stores, the container engines, the systemd user manager, the session bus, and each program that starts commands for a client, such as a terminal or a browser tool. Each entry is a default path, and the program searches for no other path.

## Agent files

The names `claude`, `codex`, `pi`, and `opencode` serve `shipped-files:four-agents-are-shipped`.

The file `opencode` names both `opencode.db` and `auth.json` under `login.files`, with the reason. OpenCode copies the logins of the second file into the first, so hiding only one of them protects nothing. It names the path `$XDG_DATA_HOME/opencode` under `session.folders`, so both files are those of the sessions. It masks `$XDG_CONFIG_HOME/opencode`. A session reads `opencode.json`, `opencode.jsonc`, `cli.json`, `AGENTS.md`, `agents`, `commands`, `skills`, and `plugins` there and cannot change them, and a key in these files is visible in the jail. The `service.json` there comes from `session_files` and holds `disabled`, so each start has a private server. The state folder and the cache of OpenCode are private. No measurement covers this form yet, so a test in the jail proves it before the file ships.

The file `codex` names `CODEX_HOME` under `session.folders`, and the file `pi` names `PI_CODING_AGENT_DIR` there. No session sees `~/.codex` or `~/.pi` of the host. The file `codex` masks `app-server-control` in the folder of the sessions, so no session reaches a server that another one started. The user documentation says that a caller who gives pi the option `--agent-dir` picks the folder, and that the jail still shows only the opened folders.

The file `codex` shows the skill folder of the user, `~/.agents/skills`, read-only.

The file `claude` masks the state folder of Claude Code, also where `CLAUDE_CONFIG_DIR` names it. A session reads `settings.json`, `CLAUDE.md`, `skills`, `agents`, `commands`, `rules`, `plugins`, and `output-styles`, and cannot change them. It keeps `projects`, `plans`, `tasks`, and `history.jsonl`, so conversations, memory, plans, and tasks stay for the next session. It has its own `.claude.json`, and it does not see `file-history`. The user documentation states what follows:

- A session can read and change the conversations and the memory of all projects, and a conversation can hold a secret. A later session, also one on the host, reads what this one wrote. A resumed conversation also restores its scheduled prompts, which Claude Code then answers with no new word of the user.
- A key under `env` in `settings.json` is visible in the jail.
- A session does not keep a new theme or a new setting, and does not have the MCP servers of the user.
- When the host replaces one of these files, the next session shows the new one.

## Facts about gh

These facts serve `shipped-files:gh-works-inside-a-clone`. They come from measurements with `gh` 2.108.0, because its public help does not state them.

- `gh` finds the repository of the current folder from the address of a git remote. It reads the address that git gives after each `insteadOf` setting.
- `gh` compares `GH_HOST` with the host of that address without a port. With a port in `GH_HOST`, it finds no repository in any clone.
- `GH_REPO` in the form `<host>:<port>/<owner>/<repo>` works with a port. It names one repository, the same in every folder.
- With the configuration key `http_unix_socket`, `gh` sends each API request as plain HTTP through that Unix socket, also where the address is `https`. The file `github` puts this key into `config.yml`, because `gh` takes it from no other file, and `gh` keeps its aliases there too. The request keeps the host `api.github.com`. With a remote on `github.com` and no `insteadOf` setting for it, `gh` uses the repository of the current clone.
- With `GH_HOST=localhost` and `http_unix_socket`, `gh` uses the repository of the current clone where `insteadOf` gives an address on `localhost`. This holds for `https`, `ssh`, and short SSH remotes. `gh repo clone` needs an `insteadOf` entry for `https://localhost/` too.
- A host without a port matches each service on that host. With `127.0.0.1`, `gh` in a clone of GitLab acted on the GitHub repository of the same name.
- `gh` sends REST requests to `/api/v3/` and GraphQL requests to `/api/graphql` of `localhost`. Absolute addresses arrive on the socket with the host `api.github.com` or `uploads.github.com` and without `/api/v3`. A redirect to a storage host arrives there too.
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
