# hyper decides where each message ends

## Context and Problem Statement

The gateway forwards large bodies. A client can also send a message that two servers read in different ways, to hide a second request.

## Considered Options

- `hyper reads and writes each message, and the project refuses the rest` — chosen.
- `a copy of the bytes of the client` — rejected: the service could then find another end of a message.

## Decision Outcome

Chosen option: `hyper` — it sends each message again with one length.

Enforced by `gateway:paths-match-after-decoding`, `gateway:hidden-body-is-refused`, `gateway:unclear-request-is-refused`, and `gateway:ambiguous-request-is-refused`.

Measured on 2026-12-28 with hyper 1.13.1, hyper-util 0.1.22, and tokio 1.55.1:

- An upload with a length, an upload in chunks, and a download of 4 GiB each kept the gateway at 9 MiB. A slow service changed nothing.
- `hyper` answers 400 to a folded header, two different lengths, a list or a sign in a length, a coding after `chunked`, a space before the colon, and a NUL.
- It breaks both connections on a bad chunk size.
- With a length and `chunked`, it forwards only `chunked`, and the hidden request never arrives.

The project must refuse or remove these, because `hyper` forwards them:

- `CONNECT`, an upgrade, and `OPTIONS *`
- no `Host`, two `Host` lines, and an absolute target
- a transfer coding other than `chunked`, such as `gzip, chunked`
- each header that `Connection` names
- `X-HTTP-Method-Override`, `X-HTTP-Method`, and `X-Method-Override`, with which a service can take a POST as a delete
- `..` and `.` segments, `//`, `%2f`, `%5c`, `%2e`, `%252f`, `%00`, `%c0%ae`, a backslash, and a broken escape such as `%zz`, which all arrive unchanged

## Consequences

- Good: The project writes no parser for HTTP.
- Bad: A bad chunk shows only after the service got the start of the request.

## Status

Accepted.
