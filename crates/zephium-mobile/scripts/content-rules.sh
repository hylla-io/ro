#!/bin/sh
# Puts the content-blocking rules into the app bundle's assets folder
# (gen/apple/assets/content-rules, which git ignores):
#   seed-webkit.json    WKContentRuleList JSON made from the bundled blocker seed
#   seed-webkit.sha256  its digest; the app names the compiled list after it
#   optional-cookie-webkit.json    the cookie-banner list's own WKContentRuleList
#                       JSON; the app compiles it only once a person switches
#                       the list on
#   optional-cookie-webkit.sha256  its digest
#   LICENSE-*.txt, NOTICE  the seed's license notices, which ship with it
# It does nothing when the rules are newer than the seed. Pass --force to
# make them again.
set -eu

crate_dir=$(cd "$(dirname "$0")/.." && pwd)
root_dir=$(cd "$crate_dir/../.." && pwd)
seed="$root_dir/assets/blocker-seed/v1"
out="$crate_dir/gen/apple/assets/content-rules"
rules="$out/seed-webkit.json"
cookie_rules="$out/optional-cookie-webkit.json"

if [ "${1:-}" != "--force" ] && [ -s "$rules" ] && [ -s "$out/seed-webkit.sha256" ] \
  && [ "$rules" -nt "$seed/release-seed.json" ] \
  && [ -s "$cookie_rules" ] && [ -s "$out/optional-cookie-webkit.sha256" ] \
  && [ "$cookie_rules" -nt "$seed/optional-release-seed.json" ]; then
  exit 0
fi

# An Xcode build phase runs this with a short PATH that leaves out rustup's
# folder; a shell that already finds cargo is not changed by this.
PATH="$PATH:$HOME/.cargo/bin"
export PATH

mkdir -p "$out"
# The xtask writes only new files; a run cut short leaves these behind.
rm -f "$rules.tmp" "$cookie_rules.tmp"
(cd "$root_dir" && cargo xtask materialize-blocker-seed-webkit --output "$rules.tmp" \
  --optional-output "$cookie_rules.tmp")
test -s "$rules.tmp"
test -s "$cookie_rules.tmp"
mv "$rules.tmp" "$rules"
mv "$cookie_rules.tmp" "$cookie_rules"
shasum -a 256 "$rules" | cut -d ' ' -f 1 > "$out/seed-webkit.sha256"
shasum -a 256 "$cookie_rules" | cut -d ' ' -f 1 > "$out/optional-cookie-webkit.sha256"
cp "$seed/LICENSE-CC-BY-SA-3.0.txt" "$seed/LICENSE-GPL-3.0.txt" "$seed/LICENSE-CC-BY-3.0.txt" \
  "$seed/NOTICE" "$out/"
echo "content rules: $(wc -c < "$rules") bytes, cookie list $(wc -c < "$cookie_rules") bytes in $out"
