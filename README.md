<div align="center">
  <img src="assets/brand/ro-logo.svg" width="96" height="96" alt="" />
  <h1>ro</h1>
  <p>A calm web browser for Mac, iPhone and iPad.</p>
  <p>
    <a href="https://scorecard.dev/viewer/?uri=github.com/hylla-io/ro"><img src="https://api.scorecard.dev/projects/github.com/hylla-io/ro/badge" alt="OpenSSF Scorecard score for hylla-io/ro" /></a>
  </p>
</div>

ro (Swedish for "inner peace" or "tranquility") is a quiet, minimal browser. It
draws pages with the system's own WebKit, keeps your data on your devices, and
stays out of the way. ro is made by Hylla, Inc.

## What ro will never do

1. **See your data.** We have no server that could.
2. **Track you, or send telemetry.**
3. **Make money.** ro is not for sale and sells nothing.
4. **Sell you AI.** You bring your own key.
5. **Close its source.**

ro contains no code that contacts a server of ours. All of its code is in this
repository, so anyone can check these claims. The
[privacy page](https://ro.hylla.io/privacy.html) lists everything ro sends,
who gets it, and when. The
[protection page](https://ro.hylla.io/protection.html) shows an outside test
of ro's tracking protection, and what ro does not stop.

## What it is

- **Mac, iPhone and iPad.** One Rust core, a Svelte interface, and each page
  in the system WebKit view.
- **Sync over your own Tailscale.** ro does not sync for you. Your devices
  talk to each other over your own Tailscale network. We are never in
  between, and we never see anything. The connection is built in, in
  Settings › Your devices. History, your library (rooms, Essentials and kept tabs),
  each device's open tabs and site icons sync. Private windows, cookies,
  sign-ins and downloads do not.
- **Work on another computer of yours.** From one Mac, you can send a piece of
  agent work to your first computer. It uses the AI key there, searches and
  reads public pages, and sends text back. It is off until you allow it. See
  [Send work to your first computer](https://ro.hylla.io/sync.html#send-work).
- **Applets.** Small web apps, each with its own entry, that open
  whole-screen or beside a page.
- **Built-in protection.** A native ad and tracker blocker, built on Brave's
  [adblock-rust](https://github.com/brave/adblock-rust) with the EasyList,
  EasyPrivacy and uBlock Origin lists. ro aims to protect you from ad
  tracking and from personalized ("surveillance") pricing; today, that means
  this blocker.
- **Privacy choices for each room.** Each room can remove tracking codes from
  links, block cookie banners, round the page size, or go strict (no
  referrer to other sites). Each one has an app setting, and a room can use
  it or choose On or Off. Copy Link leaves tracking codes out. ro does not
  hide your IP address; use a VPN you trust if that matters. See the
  [protection page](https://ro.hylla.io/protection.html#rooms).
- **Your own AI key.** Hylla offers no AI service in ro. AI features do
  nothing until you add your own key, or the address of your own AI server.
  You can change the prompts.

## Get ro

ro is at version 0.0.1, early. The Mac app is on the
[releases page](https://github.com/hylla-io/ro/releases). The iPhone and iPad
app is in TestFlight, by invitation.

Report a fault or ask for a feature in
[GitHub issues](https://github.com/hylla-io/ro/issues).

## Roadmap

What is planned and not built yet. No dates.

- **Windows and Linux.** A Windows build exists and is behind the Mac app; a
  Linux build is next. Android comes later.
- **The same protection on every desktop.** The "do not sell or share"
  signal and the removal of tracking codes from links work on Mac, iPhone
  and iPad today. Windows and Linux will get both.
- **Several computers.** Today you can link several computers, and send agent
  work to the first of them. Next: send it to any of them, and from a phone
  or tablet. Each room, project or applet names its own runner, the computer
  that does its work, with a fallback order you set.
- **Sync with no main computer.** Later, any two of your devices sync
  directly: phone and tablet, laptop and desktop.
- **Sync on Windows and Linux.**
- **Decide SmartScreen before Windows ships.** On Windows, Microsoft's
  SmartScreen check is on from the start and asks Microsoft about pages and
  downloads. A switch in Settings › Privacy turns it off. We will choose the
  default, and say it on the privacy page, before the Windows release.
- **Open question: report a fault without a GitHub account.** Today a
  report is a GitHub issue, so it needs an account. GitHub alone offers no
  way to take a report from someone who is not signed in. The ways we know
  each cost something we do not want: an email address of ours, or a small
  server of ours that files the issue. We have not chosen. Ideas are
  welcome in an issue.

## Build and check

You need the Rust toolchain in [`rust-toolchain.toml`](rust-toolchain.toml)
(through `rustup`), Node.js at the version in [`.node-version`](.node-version),
pnpm through Corepack (`corepack enable`), and Xcode. Run from the
repository root:

```sh
pnpm install --frozen-lockfile

# The Mac app, in its own development identity
pnpm dev

# Checks
pnpm --dir frame run check
pnpm --dir frame run build
pnpm --dir frame run check:styles
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo nextest run --workspace --locked
```

The iPhone and iPad app is in [`crates/ro-mobile`](crates/ro-mobile/README.md).
Its checks:

```sh
rustup target add aarch64-apple-ios-sim aarch64-apple-ios
cargo test -p ro-mobile --locked
PATH="$PWD/crates/ro-mobile/tools:$PATH" \
  cargo check -p ro-mobile --locked --target aarch64-apple-ios-sim
```

[CONTRIBUTING.md](CONTRIBUTING.md) lists every check and how CI runs them.
Read [docs/architecture.md](docs/architecture.md) for how the code is laid out.

## Security

Report a vulnerability privately. See [SECURITY.md](SECURITY.md).

## Credit and licence

ro is a fork of Zephium, MPL-2.0. The upstream project is
[Zephium](https://github.com/zephium-browser/Zephium), (c) its authors, under
the Mozilla Public License 2.0. See [NOTICE](NOTICE).

ro is licensed under the [Mozilla Public License 2.0](LICENSE).

The bundled EasyList and EasyPrivacy filter lists are used under
[CC BY-SA 3.0](assets/blocker-seed/v1/LICENSE-CC-BY-SA-3.0.txt), and uBlock
Origin's filters, unmodified, under
[GPL-3.0](assets/blocker-seed/v1/LICENSE-GPL-3.0.txt). The EasyList Cookie
List, used only where you turn on cookie-banner blocking, is used under
[CC BY 3.0](assets/blocker-seed/v1/LICENSE-CC-BY-3.0.txt); see
[the notice](assets/blocker-seed/v1/NOTICE).

ro stands on [Tauri](https://tauri.app), [Wry](https://github.com/tauri-apps/wry),
Brave's [adblock-rust](https://github.com/brave/adblock-rust),
[EasyList](https://easylist.to) and uBlock Origin's
[uAssets](https://github.com/uBlockOrigin/uAssets).
