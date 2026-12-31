# Run each recipe in the devshell: `just <recipe>` where direnv loaded it, and
# `nix develop --command just <recipe>` elsewhere.

# The host tools of the recipes. just evaluates this line before each recipe.
_host := shell("exobrain host-check git nix prek")

# The groups that the hook stages leave out. CI sets `--no-group local-only`.
filter := ""

# List the recipes.
default:
    @just --list

# Run every check: both hook stages over all files.
check: check-commit check-push

# Run the hooks of the commit stage over all files.
check-commit:
    prek run --all-files --stage pre-commit --show-diff-on-failure {{ filter }}

# Run the hooks of the push stage over all files.
check-push:
    prek run --all-files --stage pre-push --show-diff-on-failure {{ filter }}

# Run the acceptance tests, except the marked ones (CONTRIBUTING.md).
acceptance:
    cargo nextest run --test acceptance

# Format the Rust and the Nix files.
fmt:
    cargo fmt
    nix fmt -- flake.nix nix/*.nix
