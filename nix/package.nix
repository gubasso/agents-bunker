# The package of the program. Cargo.toml states its name, its version, and its
# description, and Cargo.lock pins its dependencies.
{
  lib,
  rustPlatform,
  aws-lc,
  bubblewrap,
  git,
  makeBinaryWrapper,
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
  nativeBuildInputs = [
    makeBinaryWrapper
    pkg-config
  ];
  buildInputs = [ aws-lc ];

  # The unit tests of the program. The acceptance tests have their own command.
  # A unit test reads a repository with git.
  nativeCheckInputs = [ git ];
  cargoTestFlags = [ "--bins" ];

  # The program finds bwrap on its PATH.
  postInstall = ''
    wrapProgram $out/bin/${package.name} \
      --prefix PATH : ${lib.makeBinPath [ bubblewrap ]}
  '';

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
