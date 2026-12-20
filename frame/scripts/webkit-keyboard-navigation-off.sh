#!/bin/sh
# Starts Playwright's WebKit with the Mac's "Keyboard navigation" setting off,
# for this process only, whatever the setting is on this Mac. WebKit reads
# AppleKeyboardUIMode for the running application, and an argument sets it for
# that application alone. Off is how a Mac comes and how the CI runner is, so
# Tab reaches text fields but passes over buttons, checkboxes and links, and a
# component test that walks the keyboard behaves the same here and there.
# vitest.config.ts names this file and passes the real browser in RO_WEBKIT.
exec "$RO_WEBKIT" "$@" -AppleKeyboardUIMode 0
