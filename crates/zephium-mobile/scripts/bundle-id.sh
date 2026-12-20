#!/bin/sh
# Prints the app's bundle id. It is set in one place, `identifier` in
# tauri.conf.json: Tauri, build.rs (the menu identifiers), the Xcode project
# (as RO_BUNDLE_ID) and the scripts all take it from there.
set -eu

crate_dir=$(cd "$(dirname "$0")/.." && pwd)
plutil -extract identifier raw -o - "$crate_dir/tauri.conf.json"
