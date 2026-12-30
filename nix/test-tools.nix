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

buildEnv {
  name = "agents-bunker-test-tools";
  paths = [
    direnv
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
