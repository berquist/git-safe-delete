{
  lib,
  naersk,
  git,
  installShellFiles,
  # naersk's mode: "build" for the package, "clippy" or "fmt" for a check.
  mode ? "build",
  # Path of a nightly rustfmt binary, for the nightly-only options in
  # rustfmt.toml.  Used by the "fmt" mode only.
  nightlyRustfmt ? null,
}:

assert mode == "fmt" -> nightlyRustfmt != null;

naersk.buildPackage {
  inherit mode;

  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./Cargo.toml
      ./Cargo.lock
      ./rustfmt.toml
      ./src
      ./tests
    ];
  };

  # naersk does not run the tests unless told to.
  doCheck = mode == "build";

  # The integration tests drive the real git binary against scratch
  # repositories.  The flake passes the oldest supported git here.  At run
  # time git comes from the user's PATH, so that their own git
  # configuration and credential helpers apply.
  nativeBuildInputs = [
    git
    installShellFiles
  ];

  # `git safe-delete --help` opens this man page.
  postInstall = lib.optionalString (mode == "build") ''
    "$out/bin/git-safe-delete" --man-page > git-safe-delete.1
    installManPage git-safe-delete.1
  '';

  # Lint the tests too, as `cargo clippy --all-targets` does.
  cargoBuildOptions = opts: opts ++ lib.optional (mode == "clippy") "--all-targets";

  # The stable `cargo fmt` runs the formatter that RUSTFMT names.
  RUSTFMT = if mode == "fmt" then nightlyRustfmt else null;

  meta = {
    description = "Delete a git branch only if it is merged into HEAD (or a remote's default branch), including squash and rebase merges";
    license = lib.licenses.mit;
    mainProgram = "git-safe-delete";
  };
}
