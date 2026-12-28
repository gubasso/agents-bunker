# agents-bunker

`agents-bunker` runs a coding agent in a jail that shows it only the allowed files, and serves the network services of the user through a gateway that holds every credential. It is a command-line program for Linux, on x86_64 and aarch64.

No release exists yet, and the program has no command yet.

## Development

The devshell of `flake.nix` holds the Rust toolchain and the project tools. Enter it with `nix develop`, or let direnv load it with `direnv allow`. Then run every check:

```bash
just check
```

`just` alone lists every recipe. The [contributor guide](./CONTRIBUTING.md) states the setup and the workflow of a change.

### Host requirements

[`host-requirements.toml`](./host-requirements.toml) lists each tool that the host supplies.

## Documentation

- [Contributor guide](./CONTRIBUTING.md): the setup, the checks, and the workflow of a change.
- [Security policy](./SECURITY.md): how to report a vulnerability.
- [`_docs/`](./_docs/README.md): the specifications, the decision records, the guides, and the reference pages.

## License

You can use this project under the [MIT license](./LICENSE-MIT) or the [Apache License 2.0](./LICENSE-APACHE), at your option.
