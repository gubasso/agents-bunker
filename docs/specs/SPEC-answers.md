# Answers Specification

<!--TOC-->

- [Purpose](#purpose)
- [Requirements](#requirements)
  - [`answers:redirect-is-followed-on-the-host` — The gateway follows a redirect to another host](#answersredirect-is-followed-on-the-host--the-gateway-follows-a-redirect-to-another-host)
  - [`answers:next-page-stays-local` — The next page goes through the gateway](#answersnext-page-stays-local--the-next-page-goes-through-the-gateway)
  - [`answers:broken-answer-stays-broken` — A broken answer never looks complete](#answersbroken-answer-stays-broken--a-broken-answer-never-looks-complete)

<!--TOC-->

## Purpose

How the gateway passes the answer of a service on to the client: a redirect, the address of a next page, and an answer that breaks. The decision about a request belongs to `SPEC-gateway.md`. The fields of a service file are in [the services contract](./SPEC-services/interface-contract.md).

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
