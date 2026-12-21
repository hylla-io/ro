#!/bin/bash
# Builds the release configuration for the simulator, launches it on one
# booted simulator, and fails unless it opens a web page and is still
# running afterwards. The upload script runs this first: a debug build can
# survive faults that end an optimized build at launch, and some of them end
# it only when the first page view is made.
#
# The page is opened the way a relaunch opens one: the app's saved tabs
# (tabs.json in its data folder) name a page that this script serves itself
# on 127.0.0.1, which the simulator shares with the Mac. So the release
# build takes its real path, restore -> pages::create -> PageObserver::new
# -> a WKWebView load, with no test hook in the app and no outside network.
#
# It passes only when all of these hold:
#   - the local server saw the page requested, and then the request the
#     page sends from its load event (WebKit finished loading it);
#   - the app is still running 20 s after launch, and at least 5 s after
#     the page loaded;
#   - no new crash report for the app appeared in
#     ~/Library/Logs/DiagnosticReports.
# The app's data on the simulator is kept before the run and put back after.
#
# Usage: crates/zephium-mobile/scripts/release-smoke.sh [--app <path>] [simulator udid]
#   With no udid, the first booted simulator is used.
#   --app  check this simulator app instead of building the release one
#          (CI passes the debug app it built).
set -euo pipefail

crate_dir=$(cd "$(dirname "$0")/.." && pwd)
bundle_id=$("$crate_dir/scripts/bundle-id.sh")
wait_seconds=20
settle_seconds=5
page_seconds=40
reports="$HOME/Library/Logs/DiagnosticReports"

prebuilt=
if [ "${1:-}" = --app ]; then
  prebuilt=${2:?--app needs a path}
  shift 2
fi
udid=${1:-}
if [ -z "$udid" ]; then
  udid=$(xcrun simctl list devices booted | sed -n 's/.*(\([0-9A-F-]\{36\}\)) (Booted).*/\1/p' | head -n 1)
fi
if [ -z "$udid" ]; then
  echo "error: no booted simulator; boot one or pass its udid" >&2
  exit 1
fi
if ! command -v python3 > /dev/null; then
  echo "error: python3 is needed to serve the test page" >&2
  exit 1
fi

work=$(mktemp -d)
server_pid=
data=
cleanup() {
  if [ -n "$server_pid" ]; then
    kill "$server_pid" 2> /dev/null || true
    wait "$server_pid" 2> /dev/null || true
  fi
  if [ -n "$data" ] && [ -d "$work/kept-data" ]; then
    # The app stops first, so it writes nothing over what is put back.
    xcrun simctl terminate "$udid" "$bundle_id" > /dev/null 2>&1 || true
    rsync -a --delete "$work/kept-data/" "$data/" || echo "warning: the app's data on $udid was not put back" >&2
  fi
  rm -rf "$work"
}
trap cleanup EXIT

if [ -n "$prebuilt" ]; then
  app=$prebuilt
  if [ ! -f "$app/Info.plist" ]; then
    echo "error: $app is not an app" >&2
    exit 1
  fi
else
  export PATH="$crate_dir/tools:$PATH"
  xcodebuild -project "$crate_dir/gen/apple/zephium-mobile.xcodeproj" \
    -scheme zephium-mobile_iOS -configuration release -sdk iphonesimulator \
    -destination 'generic/platform=iOS Simulator' -derivedDataPath "$work/dd" \
    build CODE_SIGNING_ALLOWED=NO RO_BUNDLE_ID="$bundle_id" > "$work/build.log" 2>&1 || {
    tail -n 40 "$work/build.log" >&2
    echo "error: the release simulator build failed" >&2
    exit 1
  }
  app=$(find "$work/dd/Build/Products/release-iphonesimulator" -maxdepth 1 -name '*.app' -type d -print | head -n 1)
  if [ -z "$app" ]; then
    echo "error: the release simulator build made no app" >&2
    exit 1
  fi
fi
executable=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$app/Info.plist")
bundle_id=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$app/Info.plist" 2> /dev/null) || {
  echo "error: $app has no bundle id; build it with RO_BUNDLE_ID set" >&2
  exit 1
}

# The page: its load event asks for one more file, so the server's log shows
# that WebKit loaded it, not only that it was asked for.
token=$(uuidgen | tr '[:upper:]' '[:lower:]')
mkdir -p "$work/site/$token"
cat > "$work/site/$token/index.html" << 'HTML'
<!doctype html>
<html lang="en">
<meta charset="utf-8">
<title>ro release smoke</title>
<p>ro release smoke</p>
<script>
addEventListener('load', () => { fetch('loaded.txt', { cache: 'no-store' }); });
</script>
</html>
HTML
echo ok > "$work/site/$token/loaded.txt"
python3 -u -m http.server --bind 127.0.0.1 --directory "$work/site" 0 \
  > "$work/server.out" 2> "$work/server.log" &
server_pid=$!
port=
for _ in $(seq 50); do
  port=$(sed -n 's/.* port \([0-9][0-9]*\).*/\1/p' "$work/server.out" | head -n 1)
  [ -n "$port" ] && break
  sleep 0.1
done
if [ -z "$port" ]; then
  cat "$work/server.out" "$work/server.log" >&2
  echo "error: the local page server did not start" >&2
  exit 1
fi
page="http://127.0.0.1:$port/$token/"

xcrun simctl terminate "$udid" "$bundle_id" > /dev/null 2>&1 || true
xcrun simctl install "$udid" "$app"

# Keep the app's data as it is, then start it from a data folder that holds
# only one saved tab, the page, in front.
data=$(xcrun simctl get_app_container "$udid" "$bundle_id" data)
ditto "$data" "$work/kept-data"
support="$data/Library/Application Support/$bundle_id"
rm -rf "$support"
mkdir -p "$support"
printf '{"tabs":[{"url":"%s","title":"ro release smoke"}],"active":0}\n' "$page" > "$support/tabs.json"

touch "$work/started"
launched=$(xcrun simctl launch --stdout="$work/app.out" --stderr="$work/app.err" "$udid" "$bundle_id")
pid=${launched##*: }
case "$pid" in
  '' | *[!0-9]*) echo "error: the launch gave no process id" >&2; exit 1 ;;
esac
launched_at=$SECONDS

fail() {
  echo "error: $1" >&2
  if [ -s "$work/app.err" ]; then
    echo "--- the app's stderr (last 20 lines):" >&2
    tail -n 20 "$work/app.err" >&2
  fi
  echo "--- the page server's log:" >&2
  cat "$work/server.log" >&2
  # The system writes a crash report a few seconds after the process ends.
  local report=
  for _ in $(seq 20); do
    report=$(find "$reports" -maxdepth 1 -newer "$work/started" -name "$executable-*.ips" -print 2> /dev/null | head -n 1 || true)
    [ -n "$report" ] && break
    kill -0 "$pid" 2> /dev/null && break
    sleep 0.5
  done
  if [ -n "$report" ]; then
    echo "crash report: $report" >&2
  fi
  exit 1
}

requested() {
  grep -q "\"GET /$token/$1 HTTP" "$work/server.log"
}

loaded_at=
while [ $((SECONDS - launched_at)) -lt "$page_seconds" ]; do
  if ! kill -0 "$pid" 2> /dev/null; then
    if requested ''; then
      fail "the app ended after its page was asked for, on $udid"
    fi
    fail "the app ended before it opened its page, on $udid"
  fi
  if requested loaded.txt; then
    loaded_at=$SECONDS
    break
  fi
  sleep 0.5
done
if [ -z "$loaded_at" ]; then
  if requested ''; then
    fail "the page was asked for, but did not finish loading within $page_seconds s, on $udid"
  fi
  fail "the app did not ask for its page within $page_seconds s, on $udid"
fi

until_alive=$((launched_at + wait_seconds))
if [ $((loaded_at + settle_seconds)) -gt "$until_alive" ]; then
  until_alive=$((loaded_at + settle_seconds))
fi
while [ "$SECONDS" -lt "$until_alive" ]; do
  kill -0 "$pid" 2> /dev/null || fail "the app ended after it loaded its page, on $udid"
  sleep 0.5
done
kill -0 "$pid" 2> /dev/null || fail "the app ended after it loaded its page, on $udid"
crashed=$(find "$reports" -maxdepth 1 -newer "$work/started" -name "$executable-*.ips" -print 2> /dev/null || true)
if [ -n "$crashed" ]; then
  fail "a crash report for $executable appeared during the run"
fi
sed 's/^/page server: /' "$work/server.log"
echo "release smoke: opened $page in $((loaded_at - launched_at)) s and still running after $((SECONDS - launched_at)) s on $udid (pid $pid)"
