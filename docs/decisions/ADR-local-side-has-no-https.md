# The local side of the gateway has no HTTPS

## Context and Problem Statement

A session reaches the gateway through a loopback port or a Unix socket of the same machine. HTTPS there needs a certificate authority that the program creates and that each client trusts.

## Considered Options

- `plain HTTP for each client` — chosen.
- `HTTPS with a local authority` — rejected: no client needs it, and its key is a secret.

## Decision Outcome

Chosen option: `plain HTTP for each client` — each client below works with it, and no real credential crosses it.

The gateway still uses HTTPS toward a service whose address is `https`. Enforced by `gateway:one-local-port-per-service`, `answers:next-page-stays-local`, and `answers:redirect-is-followed-on-the-host`.

Measured on 2026-12-28 with fake services, in a network with no way out:

- git 2.56.1: `insteadOf` turned `https`, `ssh`, and short SSH remotes into `http`. Clone, fetch, and push passed, and 512 MiB each way.
- glab 1.140.0: passes with `GITLAB_HOST=127.0.0.1:48102` and `GLAB_API_PROTOCOL=http`.
- jira 1.7.0: passes with an `http` address under `server`.
- Firecrawl Node SDK 4.61.0, its command-line program 1.32.0, and its MCP server 3.47.0: pass with `FIRECRAWL_API_URL`. They ask the gateway for the next page.
- Firecrawl Python SDK 4.63.0: passes only where the code gives `api_url`. It ignores the variable.
- gh 2.108.0 and the storage clients have records of their own.

`glab` followed absolute addresses past the gateway:

- It sent the dummy token to `gitlab.com` for the next page of `glab api --paginate`, and to the storage host of a redirect. Both stay local where the gateway changes `Link` and follows redirects.
- `glab release download` sent no token. It fetched the file and the source archive from `gitlab.com`, and a linked file from a third host.

## Consequences

- Good: No authority, key, or trust file exists.
- Bad: `glab release download` goes past the gateway. `glab api` with the path of the file does not.
- Bad: Python code that omits `api_url` calls the real service with the dummy key.
- Bad: A client with only HTTPS cannot use the gateway.

## Status

Accepted.
