# The package of the program. Cargo.toml states its name, its version, and its
# description, and Cargo.lock pins its dependencies.
{
  lib,
  rustPlatform,
  aws-lc,
  pkg-config,
}:

let
  inherit (lib.importTOML ../Cargo.toml) package;
in
rustPlatform.buildRustPackage {
  pname = package.name;
  inherit (package) version;

  # Only the files that the build reads, so that a change of a document builds
  # nothing.
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../Cargo.lock
      ../Cargo.toml
      ../src
    ];
  };
  cargoLock.lockFile = ../Cargo.lock;

  # The crate aws-lc-sys links the AWS-LC library, and nixpkgs sets it to use
  # the library of the system. pkg-config finds it.
  nativeBuildInputs = [ pkg-config ];
  buildInputs = [ aws-lc ];

  # The unit tests of the program. The acceptance tests have their own command.
  cargoTestFlags = [ "--bins" ];

  meta = {
    inherit (package) description;
    homepage = package.repository;
    license = with lib.licenses; [
      mit
      asl20
    ];
    mainProgram = package.name;
    platforms = [
      "aarch64-linux"
      "x86_64-linux"
    ];
  };
}
