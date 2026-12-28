# Shipped files interface contract

The public interface of `SPEC-shipped-files.md`: the names and the values that a user meets in the shipped files.

## Service files

These files serve `shipped-files:forges-and-services-are-shipped`.

| Name        | Port    | HTTPS | Address needed |
| ----------- | ------- | ----- | -------------- |
| `github`    | `48101` | yes   | no             |
| `gitlab`    | `48102` | no    | no             |
| `firecrawl` | `48103` | no    | no             |
| `jira`      | `48104` | no    | yes            |
| `git`       | `48105` | no    | yes            |
| `gitolite`  | `48106` | no    | yes            |
| `storage`   | `48107` | no    | no             |

The GitHub file asks for `settings.app_id` and `settings.installation_id` where the user gives a `signing_key`.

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
| `write`         | Each other change of Jira                       | `true`  | yes         | Jira                           |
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

## The credential list

The file `checks/credentials` serves `doctor:jail-shows-no-secret`. It lists the keys of SSH and GPG, the password stores, the logins of each shipped agent and tool, the client logins of each shipped service, and the sockets of the desktop, the key agents, and the container engines.

## Agent files

The names `claude`, `codex`, `pi`, and `opencode` serve `shipped-files:four-agents-are-shipped`.

The file `opencode` names both `opencode.db` and `auth.json` under `login.files`, with the reason. OpenCode copies the logins of the second file into the first, so hiding only one of them protects nothing.

## Facts about gh

These facts serve `shipped-files:gh-works-inside-a-clone`. They come from measurements with `gh` 2.108.0, because its public help does not state them.

- `gh` finds the repository of the current folder from the address of a git remote. It reads the address that git gives after each `insteadOf` setting.
- `gh` compares `GH_HOST` with the host of that address without a port. With a port in `GH_HOST`, it finds no repository in any clone.
- `GH_REPO` in the form `<host>:<port>/<owner>/<repo>` works with a port. It names one repository, the same in every folder.
- With the configuration key `http_unix_socket`, `gh` sends each API request as plain HTTP through that Unix socket, also where the address is `https`. The request keeps the host `api.github.com`. With a remote on `github.com` and no `insteadOf` setting for it, `gh` uses the repository of the current clone.
- With `GH_HOST` as a host without a port, such as `127.0.0.1`, and with `http_unix_socket`, `gh` uses the repository of the current clone also where `insteadOf` gives an address on that host. This holds for an `https` and an `ssh` remote. `gh` then sends REST requests to `/api/v3/`, GraphQL requests to `/api/graphql`, and the token of `GH_ENTERPRISE_TOKEN`.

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
