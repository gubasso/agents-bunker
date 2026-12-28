# The programs that the tests run as clients and servers, in one bin/ folder.
{
  buildEnv,
  direnv,
  gh,
  git-annex,
  gitolite,
  glab,
  openssh,
  openssl,
  python3,
  runCommand,
  util-linux,
  uv,
}:

let
  # DVC takes pytest-test-utils only for the tests of its own packages. The
  # tests of pytest-test-utils 0.1.0 fail with pytest 9.2, so nixpkgs cannot
  # build DVC. When `nix build nixpkgs#dvc` passes at the pin of flake.lock,
  # take pkgs.dvc and delete this override.
  python = python3.override {
    packageOverrides = _: prev: {
      pytest-test-utils = prev.pytest-test-utils.overridePythonAttrs { doCheck = false; };
      # The tests of webdav4 0.11.0 fail with the same pytest.
      webdav4 = prev.webdav4.overridePythonAttrs { doCheck = false; };
    };
  };
  # The tests store files on a WebDAV address, and the default DVC reaches none.
  dvc = python.pkgs.toPythonApplication (
    python.pkgs.dvc.overridePythonAttrs (prev: {
      dependencies = prev.dependencies ++ [ python.pkgs.dvc-webdav ];
    })
  );
in
buildEnv {
  name = "agents-bunker-test-tools";
  paths = [
    direnv
    dvc
    gh
    git-annex
    gitolite
    glab
    openssh # ssh and sshd
    openssl # the certificate of a storage host
    uv
    # Only `script`, which gives a test a terminal, and `python3` with its
    # standard library, for an HTTPS server, a Unix socket, and a system call.
    (runCommand "single-programs" { } ''
      mkdir -p $out/bin
      ln -s ${util-linux}/bin/script $out/bin/script
      ln -s ${python3}/bin/python3 $out/bin/python3
    '')
  ];
  pathsToLink = [ "/bin" ];
}
