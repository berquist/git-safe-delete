default:
    @just --list --unsorted

# Everything that has to pass before a commit.
check: check-fmt clippy test

# Build the debug binary.
build:
    cargo build

# Run every test.
test:
    cargo test

# Lint all targets, the tests included.  Warnings fail.
clippy:
    cargo clippy --all-targets -- --deny warnings

# rustfmt.toml has nightly-only options.  The dev shell sets RUSTFMT to a
# nightly rustfmt, which the stable `cargo fmt` then runs.

# Check the formatting.
check-fmt:
    cargo fmt --check

# Format in place.
fmt:
    cargo fmt

# cargo-tarpaulin reads its settings from tarpaulin.toml.

# Measure the test coverage.  Report: target/tarpaulin/tarpaulin-report.html.
coverage:
    cargo tarpaulin

# Build the API documentation.
doc:
    cargo doc --no-deps

# Install the binary and its man page into ~/.cargo, or $CARGO_HOME if set.
install:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo_home="${CARGO_HOME:-$HOME/.cargo}"
    cargo install --locked --path .
    mkdir --parents "$cargo_home/share/man/man1"
    "$cargo_home/bin/git-safe-delete" --man-page >"$cargo_home/share/man/man1/git-safe-delete.1"
