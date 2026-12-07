#!/usr/bin/env bash
# Regenerates the Rust <-> Dart bindings (generated files are committed).
# Needs: cargo install flutter_rust_bridge_codegen --version 2.13.0 --locked
set -euo pipefail
cd "$(dirname "$0")/.."
flutter_rust_bridge_codegen generate
# freezed output for the generated sealed classes. --force-jit: the AOT build
# script fails on packages with build hooks (Dart 3.10).
dart run build_runner build --force-jit
