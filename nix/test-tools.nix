# The programs that the tests run as clients and servers, in one bin/ folder.
{
  buildEnv,
  direnv,
  gh,
  git-annex,
  gitolite,
  glab,
  openssh,
  python3,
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
    };
  };
  dvc = python.pkgs.toPythonApplication python.pkgs.dvc;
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
    uv
  ];
  pathsToLink = [ "/bin" ];
}
