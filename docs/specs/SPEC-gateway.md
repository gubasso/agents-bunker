# Gateway Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`gateway:one-local-port-per-service` — Each enabled service has one local port](#gatewayone-local-port-per-service--each-enabled-service-has-one-local-port)
  - [`gateway:credential-is-added-on-the-host` — The gateway replaces the credential of the client](#gatewaycredential-is-added-on-the-host--the-gateway-replaces-the-credential-of-the-client)
  - [`gateway:unmatched-request-is-refused` — A request that no rule allows is refused](#gatewayunmatched-request-is-refused--a-request-that-no-rule-allows-is-refused)
  - [`gateway:refusal-wins` — A refusal wins over a permission](#gatewayrefusal-wins--a-refusal-wins-over-a-permission)
  - [`gateway:unclear-request-is-refused` — A request with no clear project or action is refused](#gatewayunclear-request-is-refused--a-request-with-no-clear-project-or-action-is-refused)
  - [`gateway:ambiguous-request-is-refused` — A request with two readings is refused](#gatewayambiguous-request-is-refused--a-request-with-two-readings-is-refused)
  - [`gateway:unknown-host-is-refused` — A request for an unknown host is refused](#gatewayunknown-host-is-refused--a-request-for-an-unknown-host-is-refused)
  - [`gateway:paths-match-after-decoding` — A path matches in its decoded and cleaned form](#gatewaypaths-match-after-decoding--a-path-matches-in-its-decoded-and-cleaned-form)
  - [`gateway:hidden-body-is-refused` — A body that hides its content is refused](#gatewayhidden-body-is-refused--a-body-that-hides-its-content-is-refused)
  - [`gateway:refusal-names-its-reason` — A refusal names its reason and its source](#gatewayrefusal-names-its-reason--a-refusal-names-its-reason-and-its-source)
  - [`gateway:refusal-has-the-form-of-the-client` — A refusal has the form that the client can read](#gatewayrefusal-has-the-form-of-the-client--a-refusal-has-the-form-that-the-client-can-read)
  - [`gateway:new-credential-needs-no-restart` — A new credential needs no restart](#gatewaynew-credential-needs-no-restart--a-new-credential-needs-no-restart)
  - [`gateway:gateway-keeps-no-record-of-requests` — The gateway keeps no record of a request](#gatewaygateway-keeps-no-record-of-requests--the-gateway-keeps-no-record-of-a-request)
  - [`gateway:gateway-has-no-remote-control` — The gateway takes no command from the network](#gatewaygateway-has-no-remote-control--the-gateway-takes-no-command-from-the-network)
  - [`gateway:gateway-answers-its-own-probe` — The gateway answers its own probe](#gatewaygateway-answers-its-own-probe--the-gateway-answers-its-own-probe)
  - [`gateway:one-port-serves-each-part-of-a-service` — One port serves each part of a service](#gatewayone-port-serves-each-part-of-a-service--one-port-serves-each-part-of-a-service)
  - [`gateway:service-can-have-a-socket` — A service can also have a Unix socket](#gatewayservice-can-have-a-socket--a-service-can-also-have-a-unix-socket)
  - [`gateway:body-can-name-the-project` — A body can name the project](#gatewaybody-can-name-the-project--a-body-can-name-the-project)
  - [`gateway:unnamed-mutation-is-refused` — A mutation that no rule names is refused](#gatewayunnamed-mutation-is-refused--a-mutation-that-no-rule-names-is-refused)
  - [`gateway:probe-tells-a-decision` — The probe tells a decision and forwards no request](#gatewayprobe-tells-a-decision--the-probe-tells-a-decision-and-forwards-no-request)
  - [`gateway:service-that-is-down-gives-502` — A service that does not answer gives 502](#gatewayservice-that-is-down-gives-502--a-service-that-does-not-answer-gives-502)

<!--TOC-->

## Purpose

The local server that stands between an agent and each service: where it listens, how it decides a request, how it adds the credential, and how it refuses. The rules of one service belong to `SPEC-services.md` and `SPEC-storage.md`, and the source of a credential belongs to `SPEC-tokens.md`. The form of a refusal and the grammar of a rule are in [the interface contract](./SPEC-gateway/interface-contract.md).

## Requirements

### `gateway:one-local-port-per-service` — Each enabled service has one local port

While the gateway runs, the gateway MUST listen on one port of its local address for each enabled service, and on no other network address. The local address is `127.0.0.2`, or `127.0.0.3` where the service file names it under `local_host`, as the file `github` does. The user documentation says that a user whose own network needs a proxy adds `127.0.0.2` and `127.0.0.3` to `NO_PROXY`. Only one gateway runs for each state folder, because two gateways that renew the same token can end a login. From the start of a gateway to its end, also while it opens no port, each other `agents-bunker gateway run` changes nothing and exits with 69. The message says to use the running gateway or to end it first. Where the service file of the gateway is there, it also says that after the end of a gateway that the user started by hand, `agents-bunker gateway restart` starts the service. The gateway closes, with no answer, each connection of a client that does not send the complete head of a request within 30 seconds, because one faulty program could otherwise use up the open files of the gateway. This time starts when the connection opens, and again after each request, when its body and its answer are complete. It holds on a Unix socket too. No body, no answer, and no wait for a service has this limit.

#### Scenario: Another machine and another gateway

- GIVEN GitHub is enabled on its port, and a gateway that the user started by hand runs, with no service file. In the test of the restart, the service file is there. In the test of a port with no request, a service answers one request after 35 seconds, and stops for 35 seconds in the middle of another answer. In the test of a socket with no request, a service has a Unix socket
- WHEN another machine opens that port on the network address of the host, and the user runs `agents-bunker gateway run` a second time, and once more after SIGKILL ended the gateway. In the test of a port with no request, six clients connect to the port of the service at the same time. The first one sends nothing, the second one sends a part of a head and then one more byte every 5 seconds, and the third one sends nothing after the answer to its first request. The fourth one pauses for 35 seconds in the body of an allowed request, the fifth one sends the request with the late answer and then a second request on the same connection, and the sixth one sends the request whose answer stops in the middle. In the test of a socket with no request, one client connects to the socket and sends nothing
- THEN the connection is refused, and on the host, `127.0.0.3` answers and `127.0.0.1` does not. The second command exits with 69, and stderr names both ways out and no command, and in the test of the restart, it also names `agents-bunker gateway restart`. The last one runs, and `gateway.lock` in the state folder has the mode 0600. In the test of a port with no request, the gateway closes each of the first three connections after 30 to 35 seconds, and sends nothing on them but the answer to the first request of the third client. Each request of the other three passes, with its whole answer. In the test of a socket with no request, the gateway closes the connection after 30 to 35 seconds, and sends nothing on it

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=gateway::one_local_port_per_service) | test(=gateway::second_gateway_names_the_restart) | test(=gateway::connection_with_no_request_is_closed) | test(=gateway::socket_with_no_request_is_closed)'`

### `gateway:credential-is-added-on-the-host` — The gateway replaces the credential of the client

When the gateway forwards a request, the gateway MUST remove each credential that the client sent, each `Cookie` included, and add the credential of the service. Before it decides a request, it also removes each header of the client with a `_` in its name, because a service that reads `_` as `-` can see a second length or a second credential. The user documentation says that such a header does not reach the service. No message and no check of `doctor` prints the credential, also not in its base64 form.

#### Scenario: A dummy token

- GIVEN a client in the jail sends `Authorization: token dummy` and `Content_Length: 5`. In the test of Firecrawl, the shipped service `firecrawl` is enabled with a fake server as its `url`, and the gateway runs
- WHEN the gateway forwards the request, once with the `form` `token {token}`, and once with `Basic {basic:foo}`. In the test of Firecrawl, a client in a session sends `POST /v2/scrape` with a body to the address in `FIRECRAWL_API_URL`, with the dummy of `FIRECRAWL_API_KEY` as `Authorization: Bearer <dummy>`
- THEN the service receives only the real credential, the second time as the base64 form of `foo:<token>`, and no header with a `_`, and the answer to the client does not hold it. In the test of Firecrawl, the server receives only the real credential and the unchanged body, the client gets the answer, and no output of the session holds the credential, its variables included

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=gateway::credential_is_added_on_the_host) | test(=shipped_files::firecrawl_works_from_a_session)'`

### `gateway:unmatched-request-is-refused` — A request that no rule allows is refused

If no rule allows a request, then the gateway MUST answer 403 and send nothing to the service.

#### Scenario: An unknown path

- GIVEN an enabled service with no rule for `PUT /admin`
- WHEN a client sends that request
- THEN the answer is 403, and the service received nothing

Verify: `cargo nextest run --test acceptance -E 'test(=gateway::unmatched_request_is_refused)'`

### `gateway:refusal-wins` — A refusal wins over a permission

Where one rule allows a request and another refuses it, the gateway MUST refuse the request.

#### Scenario: A broad read and a narrow refusal

- GIVEN one rule allows `GET /api/**` and another refuses `/api/tokens/**`
- WHEN a client sends `GET /api/tokens/self`
- THEN the answer is 403 with the reason of the second rule

Verify: `cargo nextest run --test acceptance -E 'test(=gateway::refusal_wins)'`

### `gateway:unclear-request-is-refused` — A request with no clear project or action is refused

If the gateway cannot tell the action of a request, or the project of a write, then the gateway MUST refuse the request. Where a path can name more than one project, the request passes only if each of these projects allows it. The [interface contract](./SPEC-gateway/interface-contract.md#the-project-in-a-path) states this and the two limits of a path.

#### Scenario: A request with no clear project

- GIVEN a client sends a write that names its object by an id of the service. In the test of two projects, a rule with the action `push` has the path `/projects/{project}/commits/**`, another one with this action has the path `/repos/{project}`, and `push` is allowed for `acme/*` and for `acme/bar/commits/x/commits/y`, and refused for `acme/foo` and for `acme/bar/commits/x`. In the test of the shortest project, the same holds, and `push` is also refused for `acme/foo/commits/x`. In the test of the limits, one rule allows each read of `/api/**`, and another one each read of `/files/{project}/**`
- WHEN the gateway cannot find the project of that id. In the test of two projects, a client sends a `POST` to `/projects/acme/foo/commits/x/commits/y`, to `/projects/acme/bar/commits/x/commits/y/commits/z`, to `/repos/acme/foo/`, and to `/projects/acme/baz/commits/x/commits/y`. In the test of the shortest project, it sends only the first of these requests. In the test of the limits, it reads a path below `/api/` with 4096 bytes and one with 4097, and then a path with 64 segments after `/files/` and one with 65, both with no `/` at the end
- THEN the answer is 403, and the reason says that the project is unknown. In the test of two projects, the first three answers are 403, and the reasons name `acme/foo`, `acme/bar/commits/x`, and `acme/foo`. The fourth request passes. In the test of the shortest project, the answer is 403, and the reason names the setting `projects."acme/foo".allow.push` and not the one of `acme/foo/commits/x`. In the test of the limits, the first and the third read pass. The second and the fourth answer are 403, and the reasons name the limit of 4096 bytes and the limit of 64 projects. The service received none of the refused requests

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=gateway::unclear_request_is_refused) | test(=gateway::path_with_two_projects_needs_both) | test(=gateway::path_has_limits) | test(=gateway::shortest_refused_project_is_named)'`

### `gateway:ambiguous-request-is-refused` — A request with two readings is refused

If two servers can read a request in different ways, then the gateway MUST refuse the request and send nothing to the service.

Such a request is a `CONNECT`, a `TRACE`, an upgrade, or `OPTIONS *`, or its method holds a small letter, such as `delete`. It holds no `Host` or more than one, or it names an absolute target. Its `Transfer-Encoding` is not exactly one `chunked` in lowercase, apart from spaces and tabs around the word. With no `Transfer-Encoding`, it states two different lengths for its body, in two headers or in one list, or a length that is not only digits. Its `Connection` names something other than `close`, `keep-alive`, or `TE`, in small or capital letters. Or its path holds a broken escape, a NUL, or bytes that are not valid UTF-8, such as `%c0%ae`. A `TRACE` counts, because a service that sends it back shows the credential to the client. The reason for a small letter says to write the method in capitals.

A request that names a second method is one too. The name stands in the header `X-HTTP-Method-Override`, `X-HTTP-Method`, or `X-Method-Override`, or in the field `_method` of a body, by the [interface contract](./SPEC-gateway/interface-contract.md#the-field-_method). So is a request with two content types, in two headers or with a comma outside of quotes. This paragraph and the one before it name every such request, except a path with no clear reading, by `gateway:paths-match-after-decoding`, and the GraphQL forms of `gateway:unnamed-mutation-is-refused`. A list of equal lengths can be refused too. The answer is 403. Where the request is not valid HTTP, the answer can be 400, and it then needs no reason. A request with `Transfer-Encoding: chunked` and `Content-Length` can pass. It goes out with `chunked` only, also where its lengths differ or are not only digits, and the service gets exactly the body that the gateway read. After each answer to such a request, also after a refusal, the gateway closes the connection to the client. No trailer field and no chunk extension of a client goes out, in any request. Where the gateway did not send a whole body, it uses that connection to the service for no other request and never ends the body as complete.

#### Scenario: A request with two hosts or two lengths

- GIVEN a rule allows `GET /api/items` and `POST /api/items`
- WHEN a client sends that `GET` with two `Host` headers, a `CONNECT` to the same port, a `POST` with two different lengths, once in two headers and once in one list, a `POST` with `Transfer-Encoding: chunked, chunked` and one with `Chunked`, a `GET` with `Connection: X-Foo`, and a `POST` with `Content-Length: +5` and no `Transfer-Encoding`. Then it sends a `POST` with `Transfer-Encoding: chunked` and two different lengths, both shorter than its body, which has a chunk extension and a trailer field and holds the text of a second request at its end, once to `/api/items` and once to `/other`. After that, a client breaks off in the middle of the body of a `POST`, and another client sends the `GET`
- THEN the answer to each request before the two with both headers is 400 or 403, and the one to `/other` is 403. Up to there, the service receives only the bytes of one request to `/api/items`, with `chunked` as its only length, with the whole body, and with no chunk extension and no trailer field. After each of the two, the gateway closes the connection to the client. What arrives of the `POST` that broke off never ends as complete, and the `GET` after it arrives on another connection

#### Scenario: A comment that becomes a delete

- GIVEN `comments` is allowed and `delete` is refused. In the test of the method, one rule allows each method for `/api/**`, and another one refuses `DELETE` there
- WHEN a client sends an allowed `POST` with `X-HTTP-Method-Override: DELETE`, then one with the form field `_method=delete`, then a `multipart/form-data` upload that holds this field after a file of 20 MiB, then `multipart/mixed` with this field, and then an allowed `POST` with two content types. It also sends `{"a":"x&_method=DELETE&y"}` and `{"a":"x&%5Fmethod=DELETE&y"}`, each with no content type and with the one of a form. In the test of the method, a client sends `TRACE /api/items` and `delete /api/items`
- THEN the answer to each is 403, and the service received nothing. In the test of the method, the reason for `delete` says to write the method in capitals

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=gateway::ambiguous_request_is_refused) | test(=gateway::method_is_refused_by_its_form)'`

### `gateway:unknown-host-is-refused` — A request for an unknown host is refused

If the name in the `Host` of a request is not `127.0.0.2`, not `127.0.0.3`, and, on a Unix socket, not a name under `hosts` in its service file, then the gateway MUST answer 403 and send nothing to the service. The gateway compares the name without its port and without regard to case. The same holds for each request with the header `Origin` or `Sec-Fetch-Site`, with any value, because a browser sends them for a web page, and a page of any site could otherwise use the credential. On a port, no name under `hosts` passes, because a web page can send a request with such a name and with neither header. Both checks come before the gateway adds a credential, for each service, and on a storage service also before the check of the login. The reason for one of these headers says that the gateway takes no request of a web page, and that a program on the host or in the session can send it, such as the server of the page. The user documentation says so for a page under development. It also says that an address that the user types into a browser and a desktop program that sends the headers of a browser get 403, and that a browser that sends neither header with a plain read still gets through.

#### Scenario: A client that names another server

- GIVEN in the test of a foreign host, a service file with no `hosts`, and in the test of the names under `hosts`, one that lists `api.example.com` there and sets `socket`
- WHEN in the test of a foreign host, a client sends an allowed read with the host `other.example.com` and with neither `Origin` nor `Sec-Fetch-Site`, and then one with `127.0.0.2` and one with `127.0.0.3`, each with and without a port. In the test of the names under `hosts`, it sends one with the host `api.example.com` and one with the host `other.example.com` on the socket, and then one with the host `api.example.com` on the port of the service
- THEN the answer to each request with the host `other.example.com`, and to the one with `api.example.com` on the port, is 403, and the service received none of them and no credential with them. Each other read passes

#### Scenario: A web page sends a request

- GIVEN an enabled service with a rule that allows `GET /api/items`
- WHEN a client sends that `GET` with `Origin: http://other.example.com`, then with `Sec-Fetch-Site: none`, and then with neither header
- THEN the first two answers are 403, and the reason says that the gateway takes no request of a web page and names what works instead. The service received only the third one, which passes

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=gateway::unknown_host_is_refused) | test(=gateway::foreign_host_is_refused) | test(=gateway::web_page_is_refused)'`

### `gateway:paths-match-after-decoding` — A path matches in its decoded and cleaned form

The gateway MUST match each rule, and each path pattern of `upstreams`, against the path after it decodes it, resolves each `.` and `..` segment, and merges each run of slashes into one. An encoded slash counts as a slash for the match. It goes out still encoded, and so do an encoded `;` and each sign that cannot stand in a path as it is, such as a space, a question mark, or a percent sign. Otherwise the gateway sends the path that it matched. A form that it cannot bring to one clear reading is refused. A path with a real `;` is refused, because a service can drop the rest of the segment, and the reason says to write it as `%3B`. An encoded one is part of a name, but a segment that is `.` or `..` before it is refused too. On a storage service, a `;` is part of a name in both forms, because no rule there reads a path, and some clients do not encode it. A path with a backslash after the decoding is refused too, because some services read it as a slash. The user documentation says that a path with a real backslash in a name then does not pass, and that a `;` in a name must be encoded. `agents-bunker service explain` and the probe read a path and a method in the same way as the gateway.

#### Scenario: A hidden path

- GIVEN a rule allows each method for `/api/**`, and another one refuses `/api/tokens/**`
- WHEN a client sends `GET /api/x/%2e%2e/tokens/self`, `GET /api//tokens/self`, `GET /api%2Ftokens/self`, and `GET /api/%5Ctokens/self`
- THEN the answer to each is 403, the service received nothing, and in the test of `explain`, `agents-bunker service explain` says `refused` for each, and also for `TRACE /api/items` and `delete /api/items`

#### Scenario: A `;` in a path

- GIVEN a rule allows `/api/**`, and another one refuses `/api/tokens/**`
- WHEN a client sends `GET /api/tokens;x/self`, `GET /api/a;word`, `GET /api/..a;word`, `GET /api/a;..`, and `GET /api/x/%2e%2e;word/a`, each with a real `;`, and then `GET /api/x/%2e%2e%3Bword/a`. After that, it sends `GET /api/a%3Bword`, `GET /api/..a%3Bword`, and `GET /api/a%3B..`
- THEN the answer to each of the first six is 403, and the service received none of them. The last three pass, and each one arrives with `%3B`. In the test of `explain`, `agents-bunker service explain` gives the same decision for each

#### Scenario: A project name with a slash

- GIVEN a rule allows the read of `/projects/{project}/issues`, and another one allows `/api/**`
- WHEN a client sends `GET /projects/group%2Fproject/issues`, and then `GET /api/a%3Fb%25c%20d`
- THEN the service receives the first path with its slash still encoded, and answers for the project `group/project`. The second request passes, and it arrives with the same path, each of its three signs still encoded, and with no query

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=gateway::paths_match_after_decoding) | test(=gateway::semicolon_in_a_path_is_refused) | test(=gateway::explain_reads_a_path_as_the_gateway_does)'`

### `gateway:hidden-body-is-refused` — A body that hides its content is refused

If a rule reads the body or the query of a request and the gateway cannot read all of it, then the gateway MUST refuse the request. The [interface contract](./SPEC-gateway/interface-contract.md#what-a-rule-reads) names the forms and the size that it reads. The field `_method` of `gateway:ambiguous-request-is-refused` follows this rule too, in each body that the contract names for it. Where a rule reads the body, the gateway guesses nothing, because a service can read a body in another way than its content type says.

#### Scenario: Bodies that the gateway can and cannot read

- GIVEN GitHub is enabled, `comments` is allowed for a listed project, and a rule of a second service allows `POST /upload` and reads no body
- WHEN a client sends a compressed GraphQL query, one of more than 8 MiB, and a comment as JSON with the type of a form. Then it sends to `/upload` an XML body and the plain text `payment_method = 100% done & tested "_method"`, each with the type of a form and with no content type, and two empty bodies, one of each kind
- THEN the first three answers are 403, and the reasons name the compression, the limit, and the header to add. The second service receives the other six unchanged

#### Scenario: A full disk

- GIVEN the disk of the state folder is full
- WHEN a client sends a `multipart/form-data` upload that waits there, and another client sends an allowed read
- THEN the first answer is 507 and names the disk, the service received nothing of the upload, and the read passes

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=gateway::hidden_body_is_refused) | test(=gateway::full_disk_ends_only_the_upload)'`

### `gateway:refusal-names-its-reason` — A refusal names its reason and its source

When the gateway refuses a request, the gateway MUST name the service, the reason, the setting that decides it, the command `agents-bunker service explain` with the method and the address of the request, and that the gateway refused it. A rule of a service file states the reason. The user can set the next step that a refused push names, with the key `services.<name>.push_help`.

#### Scenario: An agent tries to push

- GIVEN the default configuration of an enabled GitHub
- WHEN an agent runs `git push`
- THEN git prints that the gateway refused the push, that a push is the user's, and the text of `push_help` when it is set

Verify: `cargo nextest run --test acceptance -E 'test(=gateway::refusal_names_its_reason)'`

### `gateway:refusal-has-the-form-of-the-client` — A refusal has the form that the client can read

When the gateway refuses a request, the gateway MUST answer JSON with a field `message` to an API request of a service with a git side, and plain text to each other request.

#### Scenario: A refused API call

- GIVEN `releases` is refused
- WHEN an agent runs `gh release create v1`
- THEN `gh` prints the reason, and not only the status 403

Verify: `cargo nextest run --test acceptance -E 'test(=gateway::refusal_has_the_form_of_the_client)'`

### `gateway:new-credential-needs-no-restart` — A new credential needs no restart

When the credential of a service changes, the gateway MUST use the new one for the next request. A source with `command` follows `tokens:secret-has-a-source`.

#### Scenario: A token is replaced during a session

- GIVEN a session uses GitLab
- WHEN the program replaces the token of GitLab
- THEN the next request of the session passes, and the gateway did not restart

Verify: `cargo nextest run --test acceptance -E 'test(=gateway::new_credential_needs_no_restart)'`

### `gateway:gateway-keeps-no-record-of-requests` — The gateway keeps no record of a request

The gateway MUST log only its own start, stop, and errors, and the line of `gateway:unnamed-mutation-is-refused`, and write no header and no body of a request or an answer into any line of its log. This holds for each header name, for each level of a line, for the headers that the gateway adds itself, such as the credential of a service, and for the lines of a program that the gateway starts. The one exception is the name of a mutation in that line.

#### Scenario: Search the journal

- GIVEN a session sent requests with a body and headers
- WHEN the user searches the journal of the gateway for the text of a header
- THEN nothing matches

#### Scenario: A service fails

- GIVEN two services, each with its credential in a header of its own name, and the upstream of the first one does not answer
- WHEN a client sends a request with a header to the first one, and then the upstream of the second one closes the connection in the middle of an answer, or the client stops a download
- THEN the answer of the first one is 502, and the log of the gateway holds neither a credential nor any other header or body of a request or an answer

Verify: `cargo nextest run --test acceptance -E 'test(=gateway::gateway_keeps_no_record_of_requests)'`

### `gateway:gateway-has-no-remote-control` — The gateway takes no command from the network

The gateway MUST take its settings only from the configuration files of the user, and answer no request that changes them.

#### Scenario: A command in the jail looks for a control address

- GIVEN a session in the jail
- WHEN it opens each port of the gateway
- THEN each one is the port of an enabled service, and none changes a setting

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=gateway::gateway_has_no_remote_control) | test(=gateway::session_changes_no_setting)'`

### `gateway:gateway-answers-its-own-probe` — The gateway answers its own probe

When a client sends a `GET` to the probe path of the contract on the port of a service, the gateway MUST answer 403 with its own refusal and send nothing to the service. On a storage service, a request with no login gets 401 in its place.

#### Scenario: The service is down

- GIVEN the service behind an enabled port does not answer
- WHEN a client requests the probe path
- THEN the answer is the refusal of the gateway

Verify: `cargo nextest run --test acceptance -E 'test(=gateway::gateway_answers_its_own_probe)'`

### `gateway:one-port-serves-each-part-of-a-service` — One port serves each part of a service

Where a service file lists several `upstreams`, the gateway MUST send each request to the upstream whose path pattern matches first, with the path and the credential form of that upstream.

#### Scenario: A forge with two addresses

- GIVEN the git server and the API of a forge have different addresses, and one service file lists both
- WHEN a session runs `git fetch` and `gh api user`
- THEN each request reaches its own address, and both pass

Verify: `cargo nextest run --test acceptance -E 'test(=gateway::one_port_serves_each_part_of_a_service)'`

### `gateway:service-can-have-a-socket` — A service can also have a Unix socket

Where a service file sets `socket`, the gateway MUST also serve that service on a Unix socket of the user, with the same decisions as on its port, except for the names under `hosts`, by `gateway:unknown-host-is-refused`. The jail shows the socket of each enabled service with `client_settings`, and of no other one.

#### Scenario: The gateway restarts during a session

- GIVEN a session uses a service through its socket
- WHEN the gateway restarts, and the session sends an allowed read and a refused write through the socket
- THEN the read passes, and the answer to the write is 403

Verify: `cargo nextest run --test acceptance -E 'test(=gateway::service_can_have_a_socket)'`

### `gateway:body-can-name-the-project` — A body can name the project

Where a rule states how the body names its project, the gateway MUST take the project from the field of the body, or ask the service for the project of an id with the credential of the service. The same holds for an id in the path. The question is a read, and it is the only request that a decision can send. Where the gateway does not find the field that a rule expects, it refuses the request, and the reason names the field.

#### Scenario: A pull request through an internal id

- GIVEN a client creates a pull request with a GraphQL mutation that names the repository by an id
- WHEN the gateway decides it
- THEN the gateway finds the name of the repository, and decides by the settings of that project

Verify: `cargo nextest run --test acceptance -E 'test(=gateway::body_can_name_the_project)'`

### `gateway:unnamed-mutation-is-refused` — A mutation that no rule names is refused

If a GraphQL request holds a mutation that no rule names, then the gateway MUST refuse the request, also when a rule allows each query. For each such mutation, the gateway writes one line to its log, `unnamed mutation <service> <name>`, and the journal adds the time. The name is that of the mutation in the schema, and never an alias. It counts only in the form of a GraphQL name, and it is cut at 64 characters. The line holds nothing else of the request, and no other refusal and no probe writes one. The gateway also refuses a GraphQL request with a top-level key, in the body or in the URL, that equals `query`, `variables`, or `operationName` only when the case is ignored, and one with GraphQL text, `variables`, or `operationName` in the URL and a body, because a service can read them in another way than the gateway. An empty body counts as no body here. The reason names the form. The user documentation gives the command that lists the names with their counts, `journalctl --user -u agents-bunker -o cat | grep -o 'unnamed mutation .*' | sort | uniq -c`. It says how to allow one: the user adds the name to `graphql.mutations` of a rule in their own copy of the service file, and that copy gets no update.

#### Scenario: A new mutation of a forge

- GIVEN a rule allows each GraphQL query, and no rule names the mutation `archiveProject`
- WHEN a client sends one request that holds a query and that mutation, with the alias `note` and an argument. Then it sends an allowed query with a second key `Query`, one with a second query in the URL, and one with `operationName` in the URL and its query in the body
- THEN the answer to each is 403, and the service received nothing. The reason of the first one names the mutation, and one new line in the log holds the service and `archiveProject`, and neither the alias nor the argument. The reasons of the other three name the key `Query`, the query in the URL, and `operationName` in the URL, and these three write no line

Verify: `cargo nextest run --test acceptance -E 'test(=gateway::unnamed_mutation_is_refused)'`

### `gateway:probe-tells-a-decision` — The probe tells a decision and forwards no request

When a client sends a method, a path, and a body to the probe path with `POST`, the gateway MUST answer with the decision of that request and never forward it. To decide a request with an id, the gateway can ask for the project by `gateway:body-can-name-the-project`.

#### Scenario: Test a refused release

- GIVEN a release is refused
- WHEN a client asks the probe for the creation of a release
- THEN the answer says `refuse` with the setting, and the service received nothing

Verify: `cargo nextest run --test acceptance -E 'test(=gateway::probe_tells_a_decision)'`

### `gateway:service-that-is-down-gives-502` — A service that does not answer gives 502

If a service does not answer, then the gateway MUST answer 502 and name the service. The gateway waits at most 10 seconds for the connection, with the lookup of the name and TLS in this time. The answer itself has no time limit, because some answers take minutes. An answer with the status 101 counts as no answer, because the gateway sends on no request for an upgrade.

#### Scenario: The forge is down

- GIVEN the gateway runs, the forge refuses each connection, a second service answers with the status 101, a third one takes the connection and never answers in TLS, and a fourth one answers after 12 seconds
- WHEN a client sends an allowed read to each of them
- THEN the answer of the fourth one passes. Each other answer is 502 and says that the service did not answer. The one for the third service comes within 15 seconds, and the first two come within 5

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=gateway::service_that_is_down_gives_502) | test(=gateway::service_that_is_silent_in_tls_gives_502)'`
