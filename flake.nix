{
  description = "Delete a git branch only if it is merged into HEAD (or a remote's default branch), including squash and rebase merges";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    # The nixpkgs with git 2.43.1, the oldest git that git-safe-delete
    # supports (RHEL 8).  The package tests run with it.
    nixpkgs-git-min.url = "github:NixOS/nixpkgs/336eda0d07dc5e2be1f923990ad9fdb6bc8e28e3";
    systems.url = "github:nix-systems/default";
    flake-utils = {
      url = "github:numtide/flake-utils";
      inputs.systems.follows = "systems";
    };
    fenix = {
      url = "github:nix-community/fenix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    naersk = {
      url = "github:nix-community/naersk";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    {
      nixpkgs,
      nixpkgs-git-min,
      flake-utils,
      fenix,
      naersk,
      ...
    }:
    flake-utils.lib.eachDefaultSystem (
      system:
      let
        pkgs = nixpkgs.legacyPackages.${system};
        gitMin = nixpkgs-git-min.legacyPackages.${system}.git;
        fenixPkgs = fenix.packages.${system};
        toolchain = fenixPkgs.stable.withComponents [
          "cargo"
          "clippy"
          "rust-analyzer"
          "rust-src"
          "rustc"
          "rustfmt"
        ];
        # Nightly rustfmt, for the nightly-only options in rustfmt.toml.
        # The stable `cargo fmt` runs it through RUSTFMT.  Do not put the
        # nightly `cargo-fmt` on PATH: fenix fixes the library path of the
        # nightly `rustfmt` binary only, so its `cargo-fmt` cannot find
        # librustc_driver.
        nightlyRustfmt = "${fenixPkgs.latest.rustfmt}/bin/rustfmt";
        naersk' = pkgs.callPackage naersk {
          cargo = toolchain;
          rustc = toolchain;
          clippy = toolchain;
        };
        mkPackage =
          mode:
          pkgs.callPackage ./package.nix {
            naersk = naersk';
            git =
              assert pkgs.lib.versions.majorMinor gitMin.version == "2.43";
              gitMin;
            inherit mode nightlyRustfmt;
          };
        git-safe-delete = mkPackage "build";
      in
      {
        packages = {
          inherit git-safe-delete;
          default = git-safe-delete;
        };

        apps.default = flake-utils.lib.mkApp { drv = git-safe-delete; };

        checks = {
          inherit git-safe-delete;
          clippy = mkPackage "clippy";
          fmt = mkPackage "fmt";
        };

        devShells.default = pkgs.mkShell {
          packages = [
            toolchain
            pkgs.cargo-tarpaulin
            pkgs.git
            pkgs.nixfmt
          ];
          RUST_SRC_PATH = "${toolchain}/lib/rustlib/src/rust/library";
          RUSTFMT = nightlyRustfmt;
        };

        formatter = pkgs.nixfmt;
      }
    );
}
