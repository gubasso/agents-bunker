# AGENTS

`agents-bunker` runs a coding agent in a jail that shows it only the allowed files, and serves the network services of the user through a gateway that holds every credential. It is one Rust program for Linux. No release exists yet.

## Commands

Run each command in the development shell, `git commit` included. Outside a shell that direnv loaded, put `nix develop --command` before it.

- `just check`: both hook stages over all files. It must pass before a change lands.
- `just acceptance`: the acceptance tests, except the marked ones. The push stage runs them too, without the profile `vm`. The contributor guide explains the marks.

`just` alone lists every recipe. The [contributor guide](./CONTRIBUTING.md) states the setup, the checks, and the workflow of a change.

## Rules

- Declare each dependency once: a crate in `Cargo.toml`, a hook tool in `.pre-commit-config.yaml`, each other tool in `flake.nix`, and a tool of the host in `host-requirements.toml`.
- Add a check as a hook, with its kind and its cost in `groups`. CI runs the hook stages and holds no check of its own, except the ones that the contributor guide lists.
- Never edit a file that a tool writes. The contributor guide lists them.

<!-- BEGIN release-kit -->

## Releases

- This repository runs the release-kit convention. `rk method invariants` states what must stay true. A release needs a commit typed `feat`, `fix`, or `perf`, or a breaking change, that changed a file the package ships. A dependency update that changes what ships is `fix(deps)`, and one for development only is `chore(deps-dev)` or `build(deps-dev)`. A security update is always `fix(deps)`, also where it changes only a shipped lock file. Its body names the advisory ID: `RUSTSEC-`, `GHSA-`, or `CVE-`.
- The title of every commit that reaches the trunk MUST be a scoped Conventional Commit, because the version and the changelog come from it.
- Never author a tag, and never hand-edit a generated artifact workflow.
- Run `rk status` before changing anything under `.github/workflows/` or `.gitlab-ci.yml`, or any file `.release-kit/manifest.json` names. Before reading a gap in `rk setup check` as a setup defect, run `rk setup status`. A credential this runtime cannot reach leaves a step unknown, which is an observation boundary and not drift.
- After an rk pin move, run the upgrade through the rk-setup skill of the rk in the devshell (`rk skill show rk-setup` before `rk upgrade`), never a host copy.
- The full method is `rk method --list`. The recovery paths are `rk method recovery`.

<!-- END release-kit -->

<!-- BEGIN spec-driven-docs docs -->

## Documentation

- Load the affected specs before editing governed content: `docs/specs/SPEC-<domain>.md`. <!-- markdownlint-disable-line MD013 -->
- Treat decision records as immutable rationale and load them only when asked why. <!-- markdownlint-disable-line MD013 -->
- Read the writing style before you author or edit prose: `sdd method writing-style`. <!-- markdownlint-disable-line MD013 -->
- Write and edit step-by-step guides to the adopted guides spec, `docs/specs/SPEC-guides.md`. <!-- markdownlint-disable-line MD013 -->
- Name a document by a slug drawn from its subject, never by a number. Where its directory holds documents with no kind prefix, give that directory a `README.md` saying what it holds and what each document covers. <!-- markdownlint-disable-line MD013 -->
- For a question about this method or about operating `sdd`, run `sdd docs` and read only the topic it names. <!-- markdownlint-disable-line MD013 -->
- Run `sdd verify` before handoff. <!-- markdownlint-disable-line MD013 -->
- After an sdd pin move, run the upgrade through the sdd-setup skill of the sdd in the devshell (`sdd skill show sdd-setup` before `sdd upgrade`), never a host copy. <!-- markdownlint-disable-line MD013 -->
- Keep adopted specs, the tracking registry, and local integration instance-owned. <!-- markdownlint-disable-line MD013 -->

<!-- END spec-driven-docs docs -->
