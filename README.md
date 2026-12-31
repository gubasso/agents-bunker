# agents-bunker

`agents-bunker` runs a coding agent in a jail that shows it only the allowed files, and serves the network services of the user through a gateway that holds every credential. It is a command-line program for Linux, on x86_64 and aarch64.

No release exists yet. `agents-bunker run` starts a command in the jail:

```bash
cd ~/Projects/foo
agents-bunker run -- bash
```

To start a coding agent, read [Agents](./docs/agents.md).

The command can write in the repository of that folder and reads the other projects. The rest of the home folder is not there. [The jail](./docs/jail.md) states what a session sees, how to open and close paths, and which risks remain. [Projects](./docs/projects.md) states what a session can write in your projects, and why git on the host is not safe there. [Tools](./docs/tools.md) states how a session uses uv, cargo, Nix, direnv, and other tools.

`agents-bunker gateway run` starts the gateway in a terminal. [Services](./docs/services.md) states which services it serves today, how to set one up, and what the gateway refuses.

These parts of the configuration have no effect on a session yet:

- Each service that the [gateway does not serve yet](./docs/services.md#what-works-today), except its variables, its client files, and its [secret files](./docs/jail.md#a-secret-file), which each session hides.
- `large_files` of a project.
- `checks/credentials` and `doctor.credential_paths`. The check `no-credentials` of `agents-bunker doctor jail`, which finds a login that a session sees at the default place of a common tool, is not there yet.

These commands read the configuration in `~/.config/agents-bunker/config.toml`:

- `agents-bunker config list` prints each value in use with its level and with the file and the line that set it. `agents-bunker config get services.github.allow.push --all-levels` prints each place that sets one key.
- `agents-bunker service list` prints each enabled service with its port, its address, and its rules.
- `agents-bunker config options` prints each setting with its type, its accepted values, its default, and its meaning.
- `agents-bunker config migrate` prints the configuration in the current format.
- `agents-bunker catalog list` shows the service, tool, and agent files, and `agents-bunker catalog view services/github` prints one of them. To change a file, copy it to `~/.config/agents-bunker/services/github.toml` and edit the copy.
- `agents-bunker setup --yes` creates each missing path that a session writes.
- `agents-bunker doctor jail` counts the paths that each line of `jail.show` and `jail.write` matches, and warns about a line that matches nothing.
- `agents-bunker doctor network` says on the host whether the gateway runs, where a service is enabled.
- `agents-bunker doctor agents` names each login file that a session can read, with its reason.
- `agents-bunker doctor config` names each error of the configuration with its file and its line, says when more checks follow after a correction, and names each permission that is more open than its default.

`config list`, `config get`, and `doctor config` show the values for the project of the current folder. `--project` names another folder or a repository, such as `acme/foo`, and `--general` names no project. These commands need `git` to find the project of a folder.

## Development

The devshell of `flake.nix` holds the Rust toolchain and the project tools. Enter it with `nix develop`, or let direnv load it with `direnv allow`. This command builds the program as `target/debug/agents-bunker`:

```bash
cargo build
```

This command runs every check:

```bash
just check
```

`just` alone lists every recipe. The [contributor guide](./CONTRIBUTING.md) states the setup and the workflow of a change.

### Host requirements

[`host-requirements.toml`](./host-requirements.toml) lists each tool that the host supplies.

## Documentation

- [`docs/`](./docs/README.md): the user documentation, the specifications, the decision records, the guides, and the reference pages.
- [Contributor guide](./CONTRIBUTING.md): the setup, the checks, and the workflow of a change.
- [Security policy](./SECURITY.md): how to report a vulnerability.

## License

You can use this project under the [MIT license](./LICENSE).
