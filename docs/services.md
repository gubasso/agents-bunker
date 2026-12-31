# Services

The gateway is a local server on the host. A program sends its request to the gateway with no credential. The gateway decides the request by the rules of the service, adds the credential, and sends the request to the service. So the program never sees the credential.

## What works today

The gateway serves a service that has all of these:

- an `http://` address
- a service file with `credential.header` and `credential.form`, and with no `upstreams`, no `hosts`, and no `socket`
- no `follow_redirects = true` in its service file
- a token from a file, and not from a command, a `signing_key`, a `key`, or `rotate = true`

Each other enabled service gets no port, and one line in the log of the gateway names it. A service with no `token` at all gets its port, and the gateway answers 503 until you name a file. The shipped service files have `https://` addresses, so the gateway does not serve them today.

A session gets the variables of `session.env` in the service file of each enabled service, with the local address in them. It gets no client file of a service yet. If a client reads its address only from such a file, give it the local address yourself.

With an `http://` address, the token crosses the network with no encryption. Use such an address only for a service on this host or in a network that you trust.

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
   url = "http://tracker.example:8080"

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

## Start the gateway

Run this command in a terminal of the host. It needs no setup before it:

```bash
agents-bunker gateway run
```

The gateway runs until you press Ctrl+C or end it with a signal. It prints nothing where each service has its port. A second gateway for the same state folder does not start. A gateway that runs does not see a change of the configuration, so stop it and start it again. A new token in the token file needs no restart.

Then send a request in a second terminal, or in a session:

```bash
curl http://127.0.0.2:20001/api/items
```

Each service listens on `127.0.0.2`, or on `127.0.0.3` where its service file has `local_host = "127.0.0.3"`. If your network needs a proxy, add both addresses to `NO_PROXY`. Otherwise a client sends the request to the proxy, and it does not reach the gateway.

Each program and each user of the host can use an open port, and the gateway then adds the credential. The rules of the service decide what they can do. So allow only what each of them can do with your permissions.

If another program holds the port of a service, that service gets no port, and the log names it. Set a free `services.<name>.port`.

## The token file

The gateway reads the file again for each request, and it also reads a file that other users can read. With such a mode, each user of the host can read the token. No session can, because each session [hides the file](./jail.md#a-secret-file). To close the file, run `chmod go= <file>`.

The answer 503 means that the file is missing, empty, or no regular file, that its first line is above 8 KiB, or that the gateway cannot read it. It also means that the first line does not fit into a header. A sign outside of ASCII does not, and neither does the carriage return of a file with line ends of Windows.

In `credential.form`, `{token}` stands for the token. `{basic:<user>}` stands for the base64 form of `<user>:<token>`, such as in `Basic {basic:ada}`.

## What the gateway refuses

A request passes only where at least one rule matches it, and where the action of each matching rule is allowed. The gateway answers 403 to each other request, and the text names the service and the reason. These points can surprise you:

- A rule with an action that has `listed_only = true` refuses each request. So does a rule with `query`, `headers`, `body`, `graphql`, or `project`. The gateway does not read these parts yet.
- A header of a client with a `_` in its name does not reach the service. The gateway removes it, because a service can read `_` as `-`.
- A path with a real backslash in a name does not pass, also not in its encoded form `%5C`. Some services read it as a slash.
- The name in `Host` must be `127.0.0.2` or `127.0.0.3`. So a web page cannot reach a service through a name of its own.
- A request with the header `Origin` or `Sec-Fetch-Site` does not pass, with any value. Browsers send these two headers, and the gateway takes no request of a web page. This also holds for a page that you develop, so let the server of the page send the request. An address that you type into a browser and a desktop program that sends the headers of a browser get 403 too. A browser that sends neither header with a plain read still gets through.
- A path with a real `;` does not pass, because some services drop the rest of the segment after it. If the `;` is part of a name, send it as `%3B`. The service then gets `%3B` too.
- A client must use HTTP/1.1. The gateway refuses HTTP/1.0 and an upgrade, such as for a WebSocket.
- The gateway refuses `CONNECT` and `TRACE`, whatever the rules say. A service can answer `TRACE` with the head of the request, and the client then reads the credential.
- The gateway refuses a method with a small letter, such as `delete`, because some services read it as `DELETE`.
- The gateway removes `Authorization`, `Proxy-Authorization`, and `Cookie` of the client, and each header under `credential.remove`.

## Answers of the gateway

The answer 502 means that the service did not answer. The gateway waits 10 seconds for the connection to a service. It has no limit for the answer itself.

If a client opens a connection and sends no whole head of a request in 30 seconds, the gateway closes the connection with no answer. The same holds for the time between two requests on one connection.

The gateway keeps no record of a request.
