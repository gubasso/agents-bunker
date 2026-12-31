# Contributing

## Setup

1. Install the tools that [`host-requirements.toml`](./host-requirements.toml) lists.
2. Clone the repository, and enter the devshell with `nix develop`. If you use direnv, run `direnv allow` instead.
3. Install the git hooks:

   ```bash
   prek install
   ```

Run each command of this guide in the devshell, `git commit` included.

## Checks

`just check` runs both hook stages of `.pre-commit-config.yaml` over all files. The commit stage holds the cheap checks, and the push stage holds the costly ones. CI runs the same two stages.

The field `groups` of a hook states its kind and its cost. This command runs the security checks of the push stage:

```bash
prek run --all-files --stage pre-push --group security
```

One hook runs only on a local host:

- `lychee-system`, the link check, because an outside site can block a CI runner.

These jobs run only in CI:

- `dist-plan` and `dist-build` build the program of each supported system the way a release does. The aarch64 program needs an aarch64 runner.
- `pr-title` checks the title of a pull request, which only the forge holds.

The job `check` of CI also starts one plain jail before the hooks. This step proves only that the runner allows a jail.

## Tests

- The unit tests are in `src/`, and the commit stage runs them.
- The acceptance tests are in `tests/acceptance/`. `just acceptance` runs them, except the marked ones. The push stage also leaves out the four tests of the profile `vm`. `AGENTS_BUNKER_BIN` names another program to test than `target/debug/agents-bunker`.
- A mark is `#[ignore]` with what the test proves and which work is missing, and the change that builds the behavior removes it.
- Three acceptance tests need the systemd of a user, and they change the host. The profile `vm` in `.config/nextest.toml` names them. They fail unless `AGENTS_BUNKER_TEST_VM=1` is set, so set it only in a virtual machine that you can throw away.
- The test `jail::command_gains_no_new_privileges` fails where the caller already has `NoNewPrivs` 1, such as in the session of an agent. Run it in a terminal. The profile `vm` names it too.

The devshell sets `AGENTS_BUNKER_TEST_TOOLS` to a folder with the programs that the tests run as clients and servers. The folder is not on the `PATH` of the devshell. A test that needs it puts it on its own `PATH`.

## Settings and shipped files

- The Rust types in `src/config/types.rs` give the reader of the configuration, its messages, and `config options`. The comment of a field is the meaning that a user reads.
- The files in `src/catalog/` hold everything that the program knows about a service, a tool, or an agent. The list `SHIPPED` in `src/catalog/entries.rs` names each one.

## Workflow of a change

`master` is the only permanent branch. Each change has its own branch, in its own linked worktree.

1. Create the worktree with `rk worktree`. `rk guide worktree` states the commands.
2. Commit the change. A message follows [Conventional Commits](https://www.conventionalcommits.org/), and `committed.toml` holds its rules.
3. Squash the branch into `master` with `rk integrate`. `rk guide integration` states the steps.

release-plz opens the pull request of each release and writes the changelog. Never create a tag by hand.

## Generated files

A tool writes each of these files, so do not edit them:

- `rk`: `SECURITY.md`, `.github/workflows/pr-title.yml`, `.github/workflows/release-plz.yml`, `.release-kit/manifest.json`, and the `rk-*` skills in `.claude/skills/` and `.agents/skills/`
- `dist generate`: `.github/workflows/release.yml`, from `dist-workspace.toml`
- `sdd`: `.spec-driven-docs/manifest.json`, `docs/.markdownlint-cli2.jsonc`, the templates in `docs/`, and the `sdd-*` skills
- `cargo` and `nix`: `Cargo.lock` and `flake.lock`

`rk` and `sdd` also own the marked blocks in `AGENTS.md` and `.pre-commit-config.yaml`. The `md-toc` hook writes the table of contents of each spec of the project itself, and leaves out the specs that `sdd` renders.
