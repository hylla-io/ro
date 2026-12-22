# The privacy report

The privacy report measures what websites can see from ro. It keeps
[protection.html](protection.html) up to date.

## Run it

From the top folder of the ro source, paste this line:

```sh
cargo xtask privacy-report
```

It asks you to press Enter before anything opens. It changes nothing in
`docs/`. To publish, see below.

## What it does

1. It builds two test apps. The first time takes 25 to 45 minutes in all.
   After that it takes a few minutes.
2. It tells you what will open and waits for Enter.
3. On the Mac, a test window of ro comes to the front for 2 to 5 minutes.
   Please leave the Mac alone while it runs. The window uses a throwaway test
   profile, not your own ro. Your installed ro app is never started,
   stopped or touched.
4. Then two new iPhone and iPad simulators start in the background for about
   6 minutes. They are made for this run and deleted at the end. Your own
   simulators are never touched.
5. It prints a short summary and what changed since the last published
   numbers.

The whole run, after the first build, takes about 12 to 15 minutes.

## What it measures

On the Mac, in a real ro window:

- EFF's [Cover Your Tracks](https://coveryourtracks.eff.org/), in an ordinary
  and a private window: the verdicts, the sample size, and every row of the
  detailed table.
- The browser name (user agent) that sites see, in the request and in the
  page.
- The "do not sell or share" signal (Sec-GPC and
  `navigator.globalPrivacyControl`) in an ordinary tab, a private window and
  a popup, and with the setting off and on again.
- That known trackers are blocked while ordinary sites still load.
- That tracking codes are taken out of links when that setting is on.
- The cookie-banner list: a consent script on that list loads with the list
  off and is blocked with it on.
- The referrer: a link to another site from an ordinary room sends the site's
  address only; from a strict room it sends none. What the new page's own
  picture sends is recorded, not judged.
- The page size with Round page size off and on: the page area, `screen`,
  `screen.avail…`, `outer…`, `visualViewport`, `devicePixelRatio` and
  CSS media queries. With rounding on, the page must be a common size, and no
  value may give the unrounded size away.
- Cover Your Tracks a third time, with Round page size on, for its screen
  size row.

In each simulator:

- The trackers on the first page of a fresh install, and the seconds from
  launch to that page. ro holds pages at launch until its blocking rules are
  ready (at most 20 seconds), so this page should be blocked, and on a fresh
  install it comes a few seconds later than on the second launch. The run
  waits up to 90 seconds for it and keeps the app open until it comes.
- The browser name, the signal and the trackers again on the second launch.
  The two launches are separate rows.
- That the browser name's `Version/x.y` has exactly two numbers and they
  are the simulator system's major and minor version.
- Safari's own browser name on the same simulator: the run opens a local
  page in the simulator's Safari with `xcrun simctl openurl` and reads the
  name Safari sent. ro's name must be the same, letter for letter. If Safari
  does not load the page (a first-run screen, say), the row says "could not
  read Safari" and is not counted as a failure.
- Cover Your Tracks runs too. Its verdicts are kept as screenshots only (see
  the limits).
- The page size with Round page size off and then on, in two more short
  launches: the page area, the screen and `outer…`.

## What it contacts outside this Mac

The run prints this list before it starts.

- EFF's test sites: coveryourtracks.eff.org, firstpartysimulator.net,
  firstpartysimulator.org, trackersimulator.org, eviltracker.net,
  do-not-tracker.org, anon-stats.eff.org, www.eff.org.
- Two sites that must load, to show the network works: code.jquery.com and
  www.wikipedia.org.
- Three tracker hosts that ro must block: www.google-analytics.com,
  securepubads.g.doubleclick.net and connect.facebook.net. The test page asks
  for them. If ro fails to block one, that tracker is really contacted. That
  is the fault the test looks for.
- One consent script, https://consent.cookiebot.com/uc.js, for the
  cookie-banner check on the Mac. It is really contacted while the list is
  off; with the list on, ro must block it. The list of sites the run prints
  before it starts does not name this one yet.

Everything else stays on this Mac. The test pages come from a small server on
the Mac's own loopback address. It uses a random port and a random path.

## Where the results go

Each run writes a new folder: `target/privacy-report/<date and time>/`.

- `results.json`: everything measured (its form is below).
- `summary.txt`: the summary and the comparison it printed.
- Screenshots of the Mac window and of the simulators.
- `logs/`: the build logs, the app's log and the run's log.

`--out <folder>` writes somewhere else. A folder inside `docs/` is refused.

## Publish

1. Run it and read the summary and the comparison.
2. If the numbers are right, publish them. Either run it again with
   `--write-docs`, or publish the run you just read:

   ```sh
   cargo xtask privacy-report --from target/privacy-report/<that folder> --write-docs
   ```

3. Look at the change: `git diff docs/`. Only the parts of
   `docs/protection.html` between `privacy-report:begin` and
   `privacy-report:end` comments change, and `docs/protection-data.json`.
4. Commit and push it.

A part that did not finish is not published. The page keeps the last good
numbers for it.

## Options

- `--mac-only` (or `--no-simulators`): the Mac part only.
- `--out <folder>`: where the results go.
- `--write-docs`: update `docs/protection.html` and
  `docs/protection-data.json`.
- `--yes`: start without waiting for Enter.
- `--no-build`: use the apps built last time.
- `--from <folder>`: measure nothing; use that run's `results.json`.
- `--docs-only`: measure nothing; make the page again from the published
  data. Use it with `--write-docs` to add the "These numbers are from …"
  line once the numbers are over 45 days old.

The command ends with 0 when every check passed, 1 when one failed, and 2
when it could not run.

## Limits

- Simulators give no fingerprint numbers. A simulator borrows the Mac's chip
  and screen, so its numbers would describe no real phone.
- On the simulators, Cover Your Tracks' verdicts can only be seen in a
  screenshot. The simulator app has no way to hand the page over as data, so
  the run does not read them. The tracker check is the proof of blocking
  there. The page leaves the EFF rows out of the phone table when nobody
  has read them.
- One Mac. The numbers describe the Mac that ran the test, its screen and its
  macOS and Safari versions.
- EFF's sample moves. EFF compares you with the browsers it saw in the past
  45 days, so the bits change a little from day to day.
- The page shows none of the page size, cookie list or referrer rows yet.
  They are in `docs/protection-data.json`. The hand-written text of
  `docs/protection.html` quotes some of them, with their date; a new run
  does not change that text.
- The page has no script. It cannot know today's date, so the "These numbers
  are from …" line appears only when the page is made again (`--docs-only
  --write-docs`, or a new run with `--write-docs`).

## The form of results.json

`schema` is `ro-privacy-report/1`. A change to the form changes this name.

- `date` (YYYY-MM-DD), `startedAt`, `finishedAt`.
- `ro`: `version`, `commit`, `dirty` (true when the source had changes not
  committed).
- `host`: `macos` and `safari` versions.
- `mac`: `null` or
  - `date`, `ro`, `host`;
  - `cyt.normal` and `cyt.private`: `done`, `summary`, `verdicts`
    (`overall`, `ads`, `trackers`, `fingerprint`), `sampleSize`,
    `sampleDays`, `totalBits`, and `rows`: every row of the detailed table
    as `name`, `value`, `bits`, `oneIn`;
  - `probes.userAgent`: `header`, `navigator`, `expected` (Safari's);
  - `probes.gpc`: `ordinary`, `private`, `popup`, `settingOff`,
    `settingOn`, each `header` (the Sec-GPC value or `null`) and
    `navigator`;
  - `probes.trackers.ordinary` and `.private`: a probe set (below);
  - `probes.trackingCodes`: each case's `label`, `expected`, `observed`,
    `pass`;
  - `cyt.rounded`: the third Cover Your Tracks run, with Round page size on,
    in the same form as `cyt.normal`;
  - `probes.cookieList`: `off` and `on` (`load` or `error`),
    `settledAfterMs`, `accepted`;
  - `probes.referrer`: `ordinary`, `strict` and `strictSubresource`, each
    `label`, `expected`, `observed`, `pass`;
  - `probes.pageSize`: `off` and `on`, each `inner`, `screen`, `avail`,
    `outer`, `visual`, `dpr` and `media`; plus `window`,
    `settledAfterMs` and `screenshot`;
  - `files`, `errors`.
- `devices.iphone` and `devices.ipad`: `null` or
  - `date`, `ro`, `model`, `runtime` (such as "iOS 27.3"), `udid`;
  - `launches.first` and `launches.second`: `null` or `userAgent`
    (`header`, `navigator`), `gpc` (`header`, `navigator`), `platform`,
    `trackers` (a probe set), `firstPageMs` (from the launch to the page's
    request, or `null`), `screenshot`;
  - `sizes`: `off` and `on`, each `inner`, `screen`, `avail`, `outer`,
    `visual` and `devicePixelRatio`;
  - `safari`: `userAgent` (the name the simulator's own Safari sent, or
    `null` when it could not be read) and `read`;
  - `cyt`: `source` (`machine`, `read-by-hand`, `screenshot-only` or
    `not-run`), `verdicts` (`null` unless read), `reachedResults`,
    `screenshots`;
  - `files`, `errors`.
- A probe set maps each probe's name to `kind` (`tracker` or `control`),
  `host`, `result` (`load`, `error`, `timeout` or `null`) and `ms`.
- `checks`: each `id`, `label`, `expected`, `observed`, `pass` (`true`,
  `false`, or `null` when it could not be read).
- `notes`: what the run could not measure.
- `safety`: the test app's process and how it ended, the data folders
  removed, the simulators deleted and any left, and whether the installed ro
  app is unchanged.

`docs/protection-data.json` has the same `mac` and `devices` parts, plus
`publishedOn`. Each part keeps its own `date`, because a run that did not
finish one part leaves the older one. It leaves out what says where the Mac
is or what is on it: the time zone, local file names and simulator ids.

## The code

- `scripts/privacy-report/run.mjs`: the command.
- `scripts/privacy-report/lib/`: the Mac part, the simulator part, the test
  server, the Cover Your Tracks reader, the data and the page generator.
- `scripts/privacy-report/*.test.mjs`: the tests. They need no app, no
  simulator and no network: `node --test 'scripts/privacy-report/*.test.mjs'`.
- `xtask/src/privacy_report.rs`: the `cargo xtask` wrapper.
