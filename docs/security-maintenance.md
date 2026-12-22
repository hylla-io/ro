# Security maintenance runbook

ro deliberately treats the operating-system WebView runtime and the
application build graph as security-sensitive release inputs. The checks
described here fail closed. A red check is an instruction to review evidence,
not a deadline or advisory string to extend mechanically.

## Ownership and cadence

The release security owner reviews the macOS and WebView2 engine channels (and
WebKitGTK, while the Linux code is kept) at least weekly and again immediately before freezing a release commit. A second
maintainer reviews every floor change used for a signed artifact. The review
must happen sooner when Apple, Microsoft, WebKitGTK, RustSec, npm, a supported
distribution, or the Tauri or Wry projects publish a security notice.

Current deadlines are encoded next to their evidence in:

- `crates/ro-core/src/macos.rs`
- `crates/ro-core/src/webview2.rs`
- `crates/ro-core/src/webkitgtk.rs`
- `deny.toml` for temporary advisory exceptions

These commands check the dates. In CI an expired date is a warning; `--strict`
makes it a failure. The weekly `Security review` workflow runs both strictly
and opens an "Engine security review due" issue when either has expired:

```sh
cargo xtask check-engine-floors [--strict]
cargo xtask check-advisory-exceptions [--strict]
```

The release workflow runs the release-only gate, which applies both strictly:

```sh
cargo xtask check-release-engine-security
```

It also fails when a vendor has publicly acknowledged a browser-engine fix
that is not yet available in its supported Stable runtime. Development may
continue on the newest admitted runtime, but an unavailable vendor patch is
never treated as production release evidence.

Calendar alerts should be set for seven days before every encoded deadline.
The alerts are operational backup only; the release gate remains the
authoritative fail-closed control.

These calendar gates are deliberately stricter than installed-runtime
behavior. An overdue review blocks release publication, but does not
make time alone terminate an already installed browser. Runtime refuses only
unsupported or unparseable engines (macOS older than 14, Safari older than 26,
preview or overridden WebView2), provenance failures, security overrides, and
missing mandatory native capabilities, with a native alert and exit status 78.
Falling below the reviewed security floor, behind the newest recommendation,
past the review SLA, or onto a newer stable release line is projected as a
typed, non-fatal advisory, shown as a dismissible sidebar card. Independent facts are retained
together: no severity ranking may discard review age, a patch recommendation,
or a newer unreviewed release line.

Runtime startup never downloads this policy and never scrapes Apple,
Microsoft, or WebKitGTK pages. Those pages are unstable, unsigned inputs from
the client's perspective and would add latency, failure modes, and an
unnecessary first-party network observation. The embedded reviewed policy is
authoritative for startup. If ro later refreshes policy independently of
an application release, it must do so asynchronously through ro-signed,
rollback-resistant update metadata, persist only an authenticated newer
policy, and retain the embedded hard floor as the offline fallback.

## Checks that prove the privacy page

Three checks run by themselves on GitHub. They test what
[privacy.html](privacy.html) promises: ro sends no telemetry.

1. **Quiet at rest** (`nightly.yml`, job Quiet at rest; on GitHub's macOS
   runner, never on a person's Mac). It starts the protection QA build of ro
   ("ro test": the real app with release code generation) with a fresh
   throwaway profile and one blank window. It leaves it alone for 10 minutes,
   then quits it. Two witnesses record every outbound connection: a recording
   proxy (host and port, never a path or a body) and a packet capture that
   names the process behind each packet. One host not on
   `scripts/quiet-at-rest/allowed-hosts.json`, seen even once, fails the job.
   The job uploads the connection log and a short summary (date, commit,
   hosts). To read old logs without running anything:
   `node scripts/quiet-at-rest/run.mjs judge --dir DIR`.
   - It proves: at rest, ro's own process and its WebKit helpers reached only
     the listed hosts, in that run.
   - It cannot prove: what ro does after a person acts; what macOS does for
     ro in other processes (certificate checks by trustd, for example); a
     host behind a shared address when DNS was not seen; anything on an
     iPhone. The QA build never checks for app updates, and the shipped build
     has no update address yet.
   - Not measured yet: Apple's fraudulent-website check
     (`WKPreferences.fraudulentWebsiteWarningEnabled`, on from the start,
     Settings › Privacy & security, "Warn about fraudulent websites"). It runs
     when a page loads, and a run at rest loads none, so this job never
     triggers it. If the system updates its Safe Browsing lists in its own
     processes, the capture does not count them as ro's. Measuring it needs a
     run that opens a page with the setting on and off.
2. **App scan** (`cargo xtask check-privacy-surface` on every Rust change;
   `cargo xtask check-app-hosts` in `nightly.yml`, job App host scan).
   - On every change: the Mac and phone apps' usage-description keys,
     entitlements and the phone's privacy manifest must match
     `xtask/privacy-surface.toml`. A change shows as a diff until that file
     changes in the same review.
   - Nightly: every host name in the release binary, the built interface and
     the bundled files must be on `xtask/app-hosts.toml`, with its use and
     its reason. A test host in the shipped app fails.
   - It cannot see a host stored without a scheme (`api.github.com` is one)
     or one built from parts at run time.
3. **zizmor and OpenSSF Scorecard.** zizmor (pinned, `ci.yml`, job
   Workflows) audits every workflow on each change to `.github`. Scorecard
   (`scorecard.yml`, weekly and on each push to main) publishes a public
   score; the README shows its badge.
   - They prove: the workflows hold no known unsafe pattern, and the
     repository's supply-chain practice is scored in public.
   - They say nothing about the app's own behaviour.

A red run of any of them is read and fixed the same day. A host is added to a
list only with a true reason, and `docs/privacy.html` changes with it.

## Native-engine floor review

For each platform:

1. Read the vendor's current security advisory and release-note source, not a
   search result or version aggregator.
2. Identify every vendor-supported operating-system or stable runtime line
   ro claims to support. Preview and development channels remain hard
   failures. Decide explicitly whether a newer stable line preserves the
   mandatory native capabilities and can run with an unreviewed-runtime
   advisory; never infer that from an arbitrary numeric version alone.
3. Record the reviewed security floor, newest recommended version, their
   publication dates and source URLs, and the next review deadline together.
4. Confirm startup admission, CI packages, packaged-artifact checks, and the
   documentation all describe the same boundary.
5. Add or update boundary tests for the exact version below the hard floor,
   the floor itself, the newest recommendation, a newer stable line, a
   preview/development line, and the first instant after review expiry. Prove
   that only unsupported or unparseable runtimes reject admission and that
   below-floor, recommendation and review states map to the correct sanitized
   advisory.
6. Run the platform's packaged hostile/native suite. A source-level version
   check is not renderer-confinement or process-mitigation evidence.
7. Preserve links, command output, package metadata, and test artifacts with
   the reviewed release commit.
8. Admitted installations may run below the floor with only an advisory. Do not
   imply in release notes that every installation is fully patched merely
   because the candidate passed its release gate.

If the vendor has disclosed fixes but has not yet published a supported stable
runtime, the release remains blocked. Do not extend the review date merely to
pass the release gate. Development may continue on a documented non-release branch,
but no signed production artifact may bypass the gate.

## Dependency advisories

Rust dependency policy is enforced with the locked graph and `cargo deny`.
An exception in `deny.toml` requires an owner, reason, removal plan, and expiry
within the bounded review horizon. On expiry, remove or upgrade the dependency;
extending an exception is a new security decision and requires review.

The complete pnpm graph is checked, including development dependencies:

```sh
node scripts/ci/audit-dependencies.mjs
```

This includes development dependencies because Vite, package plugins, and
other build tools execute while producing signed artifacts. The only local
exception is GHSA-vfj7-8cjw-p6xm in build-only braces 3.0.3: the command verifies
all affected installed paths against exact patched-file hashes and exercises
hostile patterns and direct ASTs before accepting its depth-limit mitigation.
All other high/critical advisories and registry failures remain blocking.
Every moderate finding warns for review, including runtime, development-only,
mixed and unclassified occurrences. Review the advisory and exposure, then
upgrade or remove the package. A newly published moderate advisory alone must
not break main without a code or lockfile change. When this check fails:

1. Confirm the advisory and affected resolved version against the package
   registry/advisory source.
2. Determine whether the dependency executes in development, CI, release
   production, or the shipped application.
3. Upgrade or remove it and regenerate the lockfile deliberately.
4. Re-run the frontend checks and the production build.
5. If no fixed graph exists for a blocking finding, keep the release blocked.
   Do not omit development dependencies or downgrade high/critical findings as a
   workaround. Review all moderate warnings before the next release.

Registry availability is different from a vulnerability result. A network or
registry failure should be retried from the controlled release environment;
it must not be converted into a passing audit.

## Native-boundary fork maintenance

The in-tree Tauri, Tauri Runtime Wry, and Wry forks are narrow native security
adapters and therefore part of ro's trusted computing base. Monitor
upstream security releases and the files touched by every upstream change.
Follow the `REBASE.md` in each fork for every update; a version-only bump or
blind merge is prohibited. Tauri and Tauri Runtime Wry share an upstream
repository and commit, but their complete deltas, lockfiles, and validation
results remain independently reviewable.

Before a stable release, all native-platform checks must run on the immutable
candidate commit. Passing macOS tests does not substitute for Windows or Linux,
and unit tests do not substitute for packaged hostile-page, teardown, erasure,
and endurance tests.

GitHub-hosted macOS images may temporarily lag the embedded hard floor or ship
a Safari application whose build does not match the loaded WebKit framework.
CI uses such an image for source, Clippy, unit, and API-availability coverage
only; it mints no native runtime evidence. Run exact runtime admission and
principal isolation (`cargo xtask ci`) on an admitted Mac before tagging a
release. Never lower a floor, ignore a build mismatch, or relabel hosted source
coverage as release evidence to make CI green.

### Linux

ro does not ship on Linux. CI compiles and unit-tests the workspace there
but runs no native WebKitGTK sandbox job and produces no Linux runtime
evidence.

If Linux support returns, the Wayland device pass must also force GlobalShortcuts portal denial
(and separately restart the portal process) and verify that the configured
launcher chord still opens from the focused main window and closes from the
focused launcher panel. After permission is restored, verify one activation per
press, immediate fallback after an authoritative `ShortcutsChanged` removal,
and no activation after browser shutdown begins. Run this against the packaged
artifact whose installed entry is exactly `io.hylla.ro.desktop`; raw `cargo`
or `tauri dev` execution does not prove portal application identity.

A teardown-only GLib-GIO warning from a sandbox child saying that release of an
`app.ro.Sandboxed.WebProcess-*` bus name failed because its connection was
already closed is a WebKit child-process cleanup diagnostic. Do not hide it
with a GLib log handler or by weakening the WebKit sandbox. It is acceptable
only when ro exits cleanly and it is not accompanied by an
`engine: web process terminated` event, a core dump, a hang, or a surviving
auxiliary process. Any of those accompanying symptoms turns it into a native
runtime failure: retain the journal and core, record the exact WebKitGTK/GLib
versions, and keep the candidate blocked pending engine-level investigation.

## Release evidence

For every candidate, retain:

- the exact commit and annotated tag;
- native runtime and OS versions for every runner/device;
- engine-floor and advisory review output;
- the locked dependency manifests (`Cargo.lock`, `pnpm-lock.yaml`);
- packaged hostile/native and profile-erasure results;
- resource/endurance measurements;
- the release workflow run: signing, notarization, entitlement, updater
  signature, and provenance verification output.

Any source, lockfile, floor, exception, build image, signing input, or workflow
change invalidates the prior evidence and requires a new candidate run.

ro has no release workflow yet; the release procedure will be written with
it. Hosted green
checks do not supply native device evidence. Review the final downloaded assets
before publication and retain useful device results against their hashes.
