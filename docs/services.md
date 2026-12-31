# Services

The gateway is a local server on the host. A program sends its request to the gateway with no credential. The gateway decides the request by the rules of the service, adds the credential, and sends the request to the service. So the program never sees the credential.

## What works today

The gateway serves a service that has all of these:

- an `https://` or an `http://` address
- a service file with `credential.header` and `credential.form`, and with no `upstreams`, no `hosts`, and no `socket`
- no `follow_redirects = true` in its service file
- a token from a file, and not from a command, a `signing_key`, a `key`, or `rotate = true`

Each other enabled service gets no port, and one line in the log of the gateway names it. A service with no `token` at all gets its port, and the gateway answers 503 until you name a file. Of the shipped service files, the gateway serves only `firecrawl` today.

A session gets the [client settings](#client-settings) of each enabled service, with the local address in them.

With an `http://` address, the token crosses the network with no encryption. Use such an address only for a service on this host or in a network that you trust.

## Use Firecrawl

1. Write the key as the first line of a file, such as `~/secrets/firecrawl`.
2. Close the file for other users:

   ```bash
   chmod go= ~/secrets/firecrawl
   ```

3. Enable the service in `~/.config/agents-bunker/config.toml`:

   ```toml
   version = 1

   [services.firecrawl]
   token = { file = "~/secrets/firecrawl" }
   ```

4. [Start the gateway](#start-the-gateway) in a terminal of the host.
5. Start a session in a second terminal, and read a page:

   ```bash
   agents-bunker run -- bash
   curl "$FIRECRAWL_API_URL/v2/scrape" -H 'Content-Type: application/json' -d '{"url": "https://example.com"}'
   ```

The session gets two variables. `FIRECRAWL_API_URL` holds the local address, and `FIRECRAWL_API_KEY` holds a dummy key. The gateway puts your key in its place.

The shipped file lets a session read one page with `POST /v2/scrape`, and read the usage of the account below `/v2/team/`. Each other request gets the answer 403, such as a search or a crawl. To allow more, copy the file, and add a rule for each request to the copy. This command replaces a copy that you already have:

```bash
mkdir -p ~/.config/agents-bunker/services
agents-bunker catalog view services/firecrawl --shipped > ~/.config/agents-bunker/services/firecrawl.toml
```

A client that does not read `FIRECRAWL_API_URL` sends the dummy key to the server of Firecrawl, and its request fails. The public pages of Firecrawl name this variable for its command-line program. For another client, look in its documentation for a way to set the address.

## Add a service

1. Write the token as the first line of a file, such as `~/secrets/demo`.
2. Close the file for other users:

   ```bash
   chmod go= ~/secrets/demo
   ```

3. Write a service file, such as `~/.config/agents-bunker/services/demo.toml`:

   ```toml
   version = 1
   description = "The issue tracker of the team"
   port = 20001
   url = "https://tracker.example"

   [credential]
   header = "Authorization"
   form = "Bearer {token}"

   [actions.read]
   default = true
   listed_only = false
   covers = "Each read"

   [[rules]]
   action = "read"
   methods = ["GET", "HEAD"]
   path = "/api/**"
   reason = "A read changes nothing"

   [[rules]]
   action = "never"
   methods = ["*"]
   path = "/api/tokens/**"
   reason = "A token belongs to the user"

   [test]
   method = "GET"
   path = "/api/ping"
   status = 200
   ```

4. Enable the service in `~/.config/agents-bunker/config.toml`. Write `version = 1` only once, at the top of the file:

   ```toml
   version = 1

   [services.demo]
   token = { file = "~/secrets/demo" }
   ```

5. Look for errors:

   ```bash
   agents-bunker doctor config
   ```

## Allow an action

Each rule of a service file names an action, and each action has a default there. The configuration changes it, for the whole service or for one project:

```toml
[services.demo.allow]
notes = true

[services.demo.projects."acme/foo"]

[services.demo.projects."acme/*".allow]
push = true

[services.demo.projects."acme/bar".allow]
push = false
```

The value of a project wins over the value of the service, and that one wins over the default. If more than one name covers a project, the longest name that sets the action wins. In the example, `push` passes for each project of `acme` except `acme/bar`.

An action with `listed_only = true` passes only for a project that the configuration lists under `services.<name>.projects`. A table with no `allow` lists its project too, as for `acme/foo`. A name that ends in `/*` lists every project of an owner. Capitals and an end of `.git` do not count in the name of a project.

In a service with projects, each action except `read` needs `listed_only = true`. A service with no projects, such as Firecrawl, has `projects = false` in its file. No action there can have `listed_only = true`, and the configuration cannot list a project for it. `agents-bunker doctor config` names each mistake of this kind.

The gateway takes the project from the place of `{project}` in the `path` of a rule. If a rule of such an action has no `{project}`, it refuses each request, because its project is unknown.

A name can hold a slash. So with the pattern `/projects/{project}/files/**`, the path `/projects/acme/foo/files/a/files/b` can name `acme/foo` or `acme/foo/files/a`, and both must allow the request. So the gateway refuses a write where the path of a file repeats a word of the address, such as a folder `files`, and the longer name is not allowed. The same holds for a sign after `{project}` inside a segment, such as the `-` of `{project}-*`, where a later part of the path holds this sign.

For a write, put a fixed word after `{project}`. With `{project}/**`, the path of `acme/foo` also names `acme`. So the gateway refuses each write there where `acme` is not allowed, and the reason names `acme`. Such a pattern also refuses a path with more than 64 segments from the start of the project on, also for a read. A pattern holds `{project}` only once.

A pattern that ends in `{project}` matches each path below the project too, such as `acme/foo/hooks/1`. A value `false` for `acme/foo` also holds for each longer name below it, and only a longer name with a value of its own wins over it. A value `true` holds for the exact name only. Where a git server has both `acme/foo` and `acme/foo/bar`, the refusal of the first also holds for the second, and a setting that names the second opens it.

A refusal for one project counts only for a request that names the project by its present name. A read with its number, where the service file has no lookup for it, a request with an old name after a rename, or a read that covers many projects, such as a search or a GraphQL query, does not name it. The sure way is a credential that cannot reach the project.

A refusal also does not hold for a name with other signs that a service can possibly read as the same name. Examples are a dot, a space, or `%3B` at the end, and a letter in another Unicode form. So with `acme/*` allowed and `acme/foo` refused, such a name passes. The sure way is the same credential.

In a service file of your own, a repository with an end behind the name of its project, such as `acme/foo.wiki`, is a project of its own. A refusal of `acme/foo` does not hold for it, so refuse that name too.

In a service file of your own, open no address of Git LFS, such as a `POST` to an address that ends in `info/lfs/objects/batch`. An answer there can hold the token of the service itself, also for a download.

## Client settings

A service file can set up the clients of its service in each session:

```toml
[session.env]
DEMO_URL = "{gateway_url}"
DEMO_TOKEN = "dummy"

[[session.files]]
path = "~/.config/demo/client.toml"
content = """
server = "{gateway_host}"
"""
```

- `{gateway_url}` stands for the local address with `http://`, such as `http://127.0.0.2:20001`. `{gateway_host}` stands for the same address without it.
- A file under `session.files` exists only in the jail, in the place of the file of the host. Your own file does not change, and the session does not see it. If a link leads to its folder, such as a link from `~/.config/demo` into a folder of dotfiles, the session sees the link too. If a session can write in the real folder of that file, the start stops with exit code 78. The message names the file, the link, and the real place.
- The program does not fill in `{gateway_socket}` and `{settings.<key>}` yet. A service file with one of them is an error.
- Never write a real token there, because each session reads these texts.

If two enabled services set one variable, one client file, or one entry of `git.config` to different values, the start stops with exit code 78 and names both. For a variable, the same holds for a service and a tool file, and for a service and the [agent file](./agents.md) of the command. To keep both services, take the client settings of one away:

```toml
[services.demo]
client_settings = false
```

The gateway still serves this service. Its sessions get no variable and no client file, so give the local address to the client yourself.

Two client files are the same if they have the same path, with the value of each variable in it. If two different paths reach one file through a link, the program does not see it. The file of the service whose name comes first counts then. Two entries of `git.config` are the same if git reads them as one key, such as `User.name` and `user.name`.

## Start the gateway

Run this command in a terminal of the host. It needs no setup before it:

```bash
agents-bunker gateway run
```

The gateway runs until you press Ctrl+C or end it with a signal. It prints nothing where each service has its port. A second gateway for the same state folder does not start. A gateway that runs does not see a change of the configuration, so stop it and start it again. A new token in the token file needs no restart.

If a service is enabled and no gateway runs, `agents-bunker run` prints one line about it, and the session starts. The services do not answer until you start the gateway. This command on the host says whether it runs:

```bash
agents-bunker doctor network
```

Then send a request in a second terminal, or in a session:

```bash
curl http://127.0.0.2:20001/api/items
```

Each service listens on `127.0.0.2`, or on `127.0.0.3` where its service file has `local_host = "127.0.0.3"`. If your network needs a proxy, add both addresses to `NO_PROXY`. Otherwise a client sends the request to the proxy, and it does not reach the gateway.

Each program and each user of the host can use an open port, and the gateway then adds the credential. The rules of the service decide what they can do. So allow only what each of them can do with your permissions.

If another program holds the port of a service, that service gets no port, and the log names it. Set a free `services.<name>.port`.

## The certificate of a service

For an `https://` address, the gateway checks the certificate of the service and its name. No setting turns this check off. A service that does not pass gets no byte of a request, and the client gets the answer 502 with the reason.

The gateway trusts the certificate authorities of the host. For a service with an own authority, such as the GitLab server of a company, there are two ways:

- Add the authority to the authorities of the host.
- Name the authority in a variable at the start of the gateway. `SSL_CERT_FILE` names one PEM file, and `SSL_CERT_DIR` names a folder of such files.

A variable replaces the authorities of the host. If it names only your own authority, the gateway trusts no other service. To keep both, set both variables. The place of the second file depends on your system:

```bash
SSL_CERT_DIR=~/certificates SSL_CERT_FILE=/etc/ssl/certs/ca-certificates.crt agents-bunker gateway run
```

Keep such a file or folder where no session can write. The gateway reads the authorities only at its start.

## The token file

The gateway reads the file again for each request, and it also reads a file that other users can read. With such a mode, each user of the host can read the token. No session can, because each session [hides the file](./jail.md#a-secret-file). To close the file, run `chmod go= <file>`.

The answer 503 means that the file is missing, empty, or no regular file, that its first line is above 8 KiB, or that the gateway cannot read it. It also means that the first line does not fit into a header. A sign outside of ASCII does not, and neither does the carriage return of a file with line ends of Windows.

In `credential.form`, `{token}` stands for the token. `{basic:<user>}` stands for the base64 form of `<user>:<token>`, such as in `Basic {basic:ada}`.

## What the gateway refuses

A request passes only where at least one rule matches it, and where the action of each matching rule is allowed. The gateway answers 403 to each other request, and the text names the service and the reason. Where a setting of yours can allow the request, the text also names that setting. These points can surprise you:

- A rule with `query`, `body`, `graphql`, or `project` refuses each request. The gateway does not read these parts yet.
- A path can name more than one project, because the name of a project can hold a slash. The request then passes only if each of these projects allows it. The section on the [actions](#allow-an-action) gives an example.
- A header of a client with a `_` in its name does not reach the service. The gateway removes it, because a service can read `_` as `-`.
- A path has at most 4096 bytes, and it can name at most 64 projects. The length counts without the query, and after the gateway decoded the path and resolved each `.`, `..`, and double slash. The search for the projects of a path takes longer with each, and one gateway serves all sessions.
- A path with a real backslash in a name does not pass, also not in its encoded form `%5C`. Some services read it as a slash.
- The name in `Host` must be `127.0.0.2` or `127.0.0.3`. So a web page cannot reach a service through a name of its own.
- A request with the header `Origin` or `Sec-Fetch-Site` does not pass, with any value. Browsers send these two headers, and the gateway takes no request of a web page. This also holds for a page that you develop, so let the server of the page send the request. An address that you type into a browser and a desktop program that sends the headers of a browser get 403 too. A browser that sends neither header with a plain read still gets through.
- A path with a real `;` does not pass, because some services drop the rest of the segment after it. If the `;` is part of a name, send it as `%3B`. The service then gets `%3B` too.
- A client must use HTTP/1.1. The gateway refuses HTTP/1.0 and an upgrade, such as for a WebSocket.
- The gateway refuses `CONNECT` and `TRACE`, whatever the rules say. A service can answer `TRACE` with the head of the request, and the client then reads the credential.
- The gateway refuses a method with a small letter, such as `delete`, because some services read it as `DELETE`.
- The gateway removes `Authorization`, `Proxy-Authorization`, and `Cookie` of the client, and each header under `credential.remove`.
- The gateway removes `Set-Cookie` from each answer of a service, so a login with a cookie does not work through the gateway. An agent could otherwise take such a cookie and talk to the service directly, past each rule.
- The gateway also removes the header under `credential.header`, and each header under `credential.remove`, from each answer. If a service sends a renewed token in another header of its answer, add the name of that header to `credential.remove` in your own copy of the service file.
- The gateway does not look for a login in an address or in the body of an answer, so such a login reaches the client. One example is a signed address, which opens one file for a limited time. A download needs it. Another example is an answer of Git LFS.

## Answers of the gateway

The answer 502 means that the service did not answer, or that the gateway does not trust its [certificate](#the-certificate-of-a-service). The text names the reason. The gateway waits 10 seconds for the connection to a service, with TLS in this time. It has no limit for the answer itself.

If a client opens a connection and sends no whole head of a request in 30 seconds, the gateway closes the connection with no answer. The same holds for the time between two requests on one connection.

The gateway keeps no record of a request.
