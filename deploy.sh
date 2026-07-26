#!/bin/sh
set -eu

cd "$(dirname "$0")"
cargo build --release --locked
authsudo install -m755 target/release/session-dialog /usr/bin/session-dialog
