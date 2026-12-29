# agents-bunker

`agents-bunker` runs a coding agent in a jail that shows it only the allowed files, and serves the network services of the user through a gateway that holds every credential. It is a command-line program for Linux, on x86_64 and aarch64.

No release exists yet, and the program has no jail and no gateway yet. These commands work:

- `agents-bunker config options` prints each setting of `~/.config/agents-bunker/config.toml` with its type, its accepted values, its default, and its meaning. A setting has no effect yet.
- `agents-bunker config migrate` prints the configuration in the current format.
- `agents-bunker catalog list` shows the service, tool, and agent files, and `agents-bunker catalog view services/github` prints one of them. To change a file, copy it to `~/.config/agents-bunker/services/github.toml` and edit the copy.
- `agents-bunker doctor config` names each error of the configuration with its file and its line.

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
