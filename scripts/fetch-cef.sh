#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."

export CARGO_TARGET_DIR=src-tauri/target/cef-fetch

cargo run --quiet --manifest-path scripts/fetch-cef/Cargo.toml -- "$@"
