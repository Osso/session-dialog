#!/bin/sh
set -eu

cd "$(dirname "$0")"
cargo fmt --all -- --check
cargo test --locked
cargo clippy --all-targets --locked -- -D warnings
