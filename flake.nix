{
  description = "Delete a git branch only if it is merged into HEAD (or a remote's default branch), including squash merges";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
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
      flake-utils,
      fenix,
      naersk,
      ...
    }:
    flake-utils.lib.eachDefaultSystem (
      system:
      let
        pkgs = nixpkgs.legacyPackages.${system};
        toolchain = fenix.packages.${system}.stable.withComponents [
          "cargo"
          "clippy"
          "rust-analyzer"
          "rust-src"
          "rustc"
          "rustfmt"
        ];
        naersk' = pkgs.callPackage naersk {
          cargo = toolchain;
          rustc = toolchain;
          clippy = toolchain;
        };
        mkPackage =
          mode:
          pkgs.callPackage ./package.nix {
            naersk = naersk';
            inherit mode;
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
            pkgs.git
            pkgs.nixfmt
          ];
          RUST_SRC_PATH = "${toolchain}/lib/rustlib/src/rust/library";
        };

        formatter = pkgs.nixfmt;
      }
    );
}
