# Answers Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`answers:redirect-is-followed-on-the-host` — The gateway follows a redirect to another host](#answersredirect-is-followed-on-the-host--the-gateway-follows-a-redirect-to-another-host)
  - [`answers:next-page-stays-local` — The next page goes through the gateway](#answersnext-page-stays-local--the-next-page-goes-through-the-gateway)
  - [`answers:broken-answer-stays-broken` — A broken answer never looks complete](#answersbroken-answer-stays-broken--a-broken-answer-never-looks-complete)
  - [`answers:untrusted-server-gets-no-request` — A server with an untrusted certificate gets no request](#answersuntrusted-server-gets-no-request--a-server-with-an-untrusted-certificate-gets-no-request)
  - [`answers:answer-carries-no-login` — An answer carries no login to the client](#answersanswer-carries-no-login--an-answer-carries-no-login-to-the-client)

<!--TOC-->

## Purpose

How the gateway passes the answer of a service on to the client: a redirect, the address of a next page, an answer that breaks, and an answer with a login. It also says which server gets a request over `https`. The decision about a request belongs to `SPEC-gateway.md`. The fields of a service file are in [the services contract](./SPEC-services/interface-contract.md).

## Requirements

### `answers:redirect-is-followed-on-the-host` — The gateway follows a redirect to another host

Where a service file sets `follow_redirects` and the service answers an allowed read with a redirect to another host, the gateway MUST follow it itself, only to an `https` address and with no credential of the service.

If that address is not `https`, or its host does not answer, then the gateway answers 502 and names the service.

#### Scenario: A download from a storage host

- GIVEN a forge answers the download of a release file with a redirect to a storage host
- WHEN a session downloads the file with the client of the forge
- THEN the file arrives whole, and the storage host received no credential

Verify: `cargo nextest run --test acceptance -E 'test(=answers::redirect_is_followed_on_the_host)'`

### `answers:next-page-stays-local` — The next page goes through the gateway

When an answer on the port of a service names addresses of that service in its `Link` header, the gateway MUST put the local address in place of the start of each one, so that a request to the new address reaches the same address of the service.

The gateway changes no other header for this and no body.

#### Scenario: A list with two pages

- GIVEN a list of a forge has two pages, and the `Link` header of the first names the second
- WHEN a session reads the whole list with the client of the forge
- THEN the gateway received both requests, and the list is complete

Verify: `cargo nextest run --test acceptance -E 'test(=answers::next_page_stays_local)'`

### `answers:broken-answer-stays-broken` — A broken answer never looks complete

If a service or a storage host closes the connection in the middle of an answer, then the gateway MUST close the connection to the client and never end the body as complete.

The gateway sends on only a request that came as HTTP/1.1, and as HTTP/1.1, and answers one of HTTP/1.0 with 403, because a client of HTTP/1.0 cannot always see that an answer broke.

#### Scenario: A download breaks

- GIVEN a service sends half of a file and closes the connection
- WHEN a client downloads the file through the gateway, and then another client sends the same headers with HTTP/1.0, and a third one starts with HTTP/2
- THEN the first client reports an error, and not a complete file. The answer to the second one is 403 and names HTTP/1.0, and the service received nothing from the second and the third one

Verify: `cargo nextest run --test acceptance -E 'test(=answers::broken_answer_stays_broken)'`

### `answers:untrusted-server-gets-no-request` — A server with an untrusted certificate gets no request

If a server that the program reaches over `https` shows a certificate that the program does not trust, or one for another name, then the program MUST send no byte of the request to that server, and the gateway answers 502 and names the service and the certificate as the reason.

This holds for each request that the program itself sends to a service: one of a client, one of `agents-bunker service test`, the question for the project of an id, and each request that renews or rotates a token. It also holds for the address of a redirect. After a renewal that fails for this reason, `tokens:failed-renewal-keeps-the-token` holds, and where the service then has no usable credential, the answer is that of `tokens:service-with-no-token-says-so`. Where `agents-bunker service test`, `agents-bunker setup token`, or `agents-bunker doctor` shows this error, it gives the same reason. The rule does not cover the connections of another program, such as rclone for a storage service or the command of a secret source. For an SSH server, `services:ssh-server-is-verified` holds.

The program trusts the authorities of the host. Where `SSL_CERT_FILE` or `SSL_CERT_DIR` is set in its environment, only the authorities in that file or in those folders count, and where both are set, those of both. Where systemd runs the gateway, it does not get a variable that only a shell sets.

The user documentation says that no key turns this check off. For an own authority, such as that of the GitLab server of a company, it names two ways: the user adds it to the authorities of the host, or names it in one of the two variables. It says that a variable replaces the authorities of the host, so the trust in each other service gets lost with a variable that names only an own authority. The way out is to set both: `SSL_CERT_DIR` to the folder with the own authority, and `SSL_CERT_FILE` to the file with the authorities of the host. The user documentation says that for a gateway that systemd runs, the user sets the variable for the systemd user manager, and also in the shell for a command that itself sends a request to a service, such as `agents-bunker setup token`, and that the user runs `agents-bunker gateway restart` after a change of the authorities. It advises to keep such a file or folder where no session can write.

#### Scenario: A server with a wrong certificate

- GIVEN two services with an `https://` address, each with a credential. The first server shows a certificate of an authority that the gateway does not trust. The second one shows a certificate of a trusted authority for another name
- WHEN a client sends an allowed read to each service. In the test of `service test`, the user only runs `agents-bunker service test` for each
- THEN each answer is 502 and names the service and the certificate. In the test of `service test`, each exit code is 69, and the output names the service and the certificate. In both tests, neither server received a request or a credential

#### Scenario: A renewal at a server with a wrong certificate

- GIVEN a service renews its token with a `signing_key` and has no token yet, and the server of the renewal shows a certificate of an authority that the gateway does not trust
- WHEN the gateway starts, and then a client sends an allowed read
- THEN the gateway opened a connection to the server of the renewal, this server received no request and no secret, and the answer to the client is 503 and says `the renewal of the token failed`

#### Scenario: A server with an own authority

- GIVEN the certificate of a server comes from an authority that the test made and the host does not know, and `SSL_CERT_FILE` of the gateway names the file of this authority
- WHEN a client sends an allowed read, and then the same read to a gateway that has only `SSL_CERT_DIR`, with the folder of that file
- THEN both reads pass, and the server received each one with the credential of the service

Verify: `cargo nextest run --run-ignored all --test acceptance -E 'test(=answers::untrusted_server_gets_no_request) | test(=answers::renewal_sends_no_secret_to_an_untrusted_server) | test(=answers::server_with_an_own_authority_gets_the_request) | test(=answers::service_test_names_an_untrusted_certificate)'`

### `answers:answer-carries-no-login` — An answer carries no login to the client

When the gateway passes an answer on to the client, the gateway MUST remove `Set-Cookie`, `Set-Cookie2`, and each header that the service file names in a `credential.header` or a `credential.remove`, also in one of a part under `upstreams`.

This holds for each service and for each answer, also for an error, for the trailer fields after a body, and for the answer of the other host after a redirect. A service can answer a request that has a token with the cookie of a new login, and a client with that cookie could talk to the service directly, past each rule. The gateway keeps no cookie of an answer and sends none with a later request.

Beside `credential.remove`, the user documentation states two limits. It says that a service can also give a new token in a header with another name, and that the user then adds this name to `credential.remove` in their own copy of the service file. It also says that a login in an address or in the body of an answer reaches the client, because the gateway does not look for it there. One example is an address that opens one file for a limited time. Only `follow_redirects` keeps it away, and only where it is the address of a redirect. Another example is Git LFS, whose answer can hold the token of the service itself. So the user opens no address of Git LFS in an own service file.

#### Scenario: A service that starts a login session

- GIVEN a service has `credential.header` = `X-Token` and `X-Renewed` under `credential.remove`, and it answers each request with two `Set-Cookie` headers, one `Set-Cookie2`, `X-Token`, `X-Renewed`, and `X-Other`
- WHEN a client sends an allowed read with `Cookie: a=b`, and then the same read again
- THEN each answer holds `X-Other` and none of the other headers, and the service received no `Cookie`

Verify: `cargo nextest run --test acceptance -E 'test(=answers::answer_carries_no_login)'`
