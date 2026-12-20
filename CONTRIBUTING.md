# Contributing to ro

ro has one owner. Open an issue before a large change, a new dependency or a
change of default. Small fixes can go straight to a pull request. Coding agents
also follow [AGENTS.md](AGENTS.md).

## Setup

- Rust through `rustup`; [rust-toolchain.toml](rust-toolchain.toml) pins the
  version, rustfmt and Clippy.
- Node.js at the version in [.node-version](.node-version), and the pnpm
  version in [package.json](package.json) (`corepack enable`).
- Xcode with the iOS simulator runtime, for the Mac and the mobile app.
- `cargo-nextest` and `cargo-deny`, at the versions pinned in
  [ci.yml](.github/workflows/ci.yml).

```sh
pnpm install --frozen-lockfile
pnpm dev     # the Mac app, in the development identity app.zephium.dev
pnpm build   # packages the Mac app; not a check
```

The development build keeps its own profile. Never test against the installed
app or its profile, and never change system settings or sign in as part of an
automated check.

## Checks

The workflows in [.github/workflows](.github/workflows) are the source of
truth. A skipped job is not a pass.

Frontend (`ci.yml`, job Frontend):

```sh
node --test scripts/ci/audit-dependencies.test.mjs
node scripts/ci/audit-dependencies.mjs
pnpm --dir frame run check
node scripts/test-semantic-cdp-action.mjs
pnpm --dir frame run build
pnpm --dir frame run check:styles
```

`check` runs i18n generation, Svelte and TypeScript checks, ESLint,
Stylelint, Prettier, Knip and the unit tests.

Interface components in headless WebKit (`components.yml`; on a pull request
with the `full-ui-tests` label, or by hand):

```sh
pnpm --dir frame run i18n
pnpm --dir frame exec playwright install webkit
pnpm --dir frame run test:component
```

Rust policy (`ci.yml`, job Rust policy):

```sh
cargo fmt --all -- --check
node scripts/blocker-scriptlets/library.test.mjs
node --test scripts/test-autofill-focus.mjs
cargo xtask check-engine-floors
cargo xtask check-advisory-exceptions
cargo fetch --locked
for fork in adblock tauri tauri-runtime-wry wry; do
  cargo fetch --locked --manifest-path "vendor/${fork}/Cargo.toml"
done
cargo xtask check-security-fork-locks
cargo xtask check-agentic-probe-boundary
cargo deny --locked check
```

Rust on macOS (`ci.yml`, job Rust (macOS)):

```sh
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy --workspace --lib --locked -- -D warnings
cargo test -p tauri-plugin-updater --lib --locked
cargo nextest run --workspace --locked --profile ci
```

After nextest, `git status` must show no change to the generated IPC files
in `frame/src/shared/ipc`. The same job also compiles the bundled blocker
seed in native WebKit and runs `scripts/blocker-scriptlets/run.sh` and
`scripts/blocker-corpus/test-record.sh`; those open native test views.

CI also builds and tests on Windows (job Rust (Windows)) while that code is
in the tree. ro does not ship on Windows.

iPhone and iPad (`mobile.yml`; see
[crates/zephium-mobile/README.md](crates/zephium-mobile/README.md)):

```sh
cargo test -p zephium-mobile --locked
PATH="$PWD/crates/zephium-mobile/tools:$PATH" \
  cargo clippy -p zephium-mobile --all-targets --locked --target aarch64-apple-ios-sim --no-deps -- -D warnings
```

`cargo xtask ci` is a larger local aggregate. It does not replace the hosted
jobs.

## Pull requests

- One problem per pull request, on a short task branch.
- Scoped conventional commits and titles: `fix(tabs): keep focus`.
- Say what you changed, why, and which checks you ran, on which host.
- Add tests for changed behaviour, including refusal paths.
- Never suppress a lint or weaken a test to pass.

Report vulnerabilities privately, as [SECURITY.md](SECURITY.md) says.
Contributions are under the [MPL-2.0](LICENSE).
