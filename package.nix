{
  lib,
  naersk,
  git,
  # naersk's mode: "build" for the package, "clippy" or "fmt" for a check.
  mode ? "build",
}:

naersk.buildPackage {
  inherit mode;

  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./Cargo.toml
      ./Cargo.lock
      ./src
      ./tests
    ];
  };

  # naersk does not run the tests unless told to.
  doCheck = mode == "build";

  # The integration tests drive the real git binary against scratch
  # repositories.  At run time git comes from the user's PATH, so that
  # their own git configuration and credential helpers apply.
  nativeBuildInputs = [ git ];

  # Lint the tests too, as `cargo clippy --all-targets` does.
  cargoBuildOptions = opts: opts ++ lib.optional (mode == "clippy") "--all-targets";

  meta = {
    description = "Delete a git branch only if it is merged into HEAD (or a remote's default branch), including squash merges";
    license = lib.licenses.mit;
    mainProgram = "git-safe-delete";
  };
}
