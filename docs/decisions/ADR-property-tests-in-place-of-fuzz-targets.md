# Property tests take the place of fuzz targets

## Context and Problem Statement

The gateway reads paths and requests that a hostile client can write. Fixed examples miss inputs that nobody thought of.

## Considered Options

- `property tests in the unit tests` — chosen.
- `fuzz targets` — rejected: they need a package that is split in two, and they cover the same functions.

## Decision Outcome

Chosen option: `property tests in the unit tests` — they give random input to the path and to the rules in each commit.

- The input for a path comes from the pieces that two servers read in two ways, such as `%2F`, `..`, `;`, and a broken escape.
- Each input that breaks a property becomes a fixed unit test.
- `hyper` reads the raw bytes of a request, by [its own record](./ADR-hyper-frames-each-message.md). The project writes no parser for them.

Enforced by `gateway:paths-match-after-decoding` and `gateway:refusal-wins`.

## Consequences

- Good: No second package, no second toolchain, and no job of its own.
- Bad: A property test tries a few hundred inputs in each run, and a fuzz target tries millions.

## Status

Accepted.
