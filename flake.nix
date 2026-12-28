{
  description = "agents-bunker: the program, its development shell, and its test tools";

  # `exobrain outdated` in .envrc warns about an old pin. `flake-edit update
  # <input>` moves the tag of an input together with flake.lock.
  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    # rk, the release tool. Its flake pins an earlier rk and an sdd for its own
    # development. The follows leave one rk and one sdd in flake.lock.
    release-kit = {
      url = "github:gubasso/release-kit/v0.12.7";
      inputs = {
        nixpkgs.follows = "nixpkgs";
        release-kit.follows = "";
        rust-overlay.follows = "rust-overlay";
        spec-driven-docs.follows = "spec-driven-docs";
      };
    };
    # sdd, the documentation tool, with the same follows.
    spec-driven-docs = {
      url = "github:gubasso/spec-driven-docs/v0.20.2";
      inputs = {
        nixpkgs.follows = "nixpkgs";
        release-kit.follows = "release-kit";
        rust-overlay.follows = "rust-overlay";
        spec-driven-docs.follows = "";
      };
    };
  };

  outputs =
    {
      self,
      nixpkgs,
      rust-overlay,
      release-kit,
      spec-driven-docs,
    }:
    let
      forSystems =
        systems: f:
        nixpkgs.lib.genAttrs systems (
          system:
          f (
            import nixpkgs {
              inherit system;
              overlays = [ (import rust-overlay) ];
            }
          )
        );
      # The systems that the program supports.
      forAllSystems = forSystems [
        "aarch64-linux"
        "x86_64-linux"
      ];
      # The systems of the development shell. rk and sdd publish a package for
      # x86_64-linux only.
      forDevSystems = forSystems [ "x86_64-linux" ];
      rustToolchain = pkgs: pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
    in
    {
      packages = forAllSystems (
        pkgs:
        let
          toolchain = rustToolchain pkgs;
        in
        {
          # The package builds with the toolchain of rust-toolchain.toml.
          default = pkgs.callPackage ./nix/package.nix {
            rustPlatform = pkgs.makeRustPlatform {
              cargo = toolchain;
              rustc = toolchain;
            };
          };
          test-tools = pkgs.callPackage ./nix/test-tools.nix { };
        }
      );

      # `nix fmt` and the nixfmt hook run the same nixfmt.
      formatter = forAllSystems (pkgs: pkgs.nixfmt);

      # The shell holds each tool that neither Cargo.toml nor
      # .pre-commit-config.yaml can declare. The host supplies the tools that
      # host-requirements.toml lists.
      devShells = forDevSystems (
        pkgs:
        let
          inherit (pkgs.stdenv.hostPlatform) system;
        in
        {
          default = pkgs.mkShell {
            packages = [
              (rustToolchain pkgs)
              pkgs.cargo-deny
              pkgs.cargo-nextest
              pkgs.just

              # The programs that the program runs.
              pkgs.bubblewrap
              pkgs.rclone

              # The documentation and the release.
              spec-driven-docs.packages.${system}.default
              release-kit.packages.${system}.default
              pkgs.cargo-dist
              pkgs.release-plz

              # The hooks that .pre-commit-config.yaml cannot build.
              pkgs.lychee
              pkgs.nixfmt
              pkgs.statix
              # The runtime of the markdownlint-cli2 hook.
              pkgs.nodejs
            ];

            # The folder of the test tools. The shell leaves it out of PATH, and
            # only a test puts it on its own PATH.
            AGENTS_BUNKER_TEST_TOOLS = "${self.packages.${system}.test-tools}/bin";
          };
        }
      );

      checks = forAllSystems (pkgs: {
        package = self.packages.${pkgs.stdenv.hostPlatform.system}.default;
      });
    };
}
