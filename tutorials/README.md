# Tutorials

Step-by-step tutorials for ro, made from one source: each tutorial is one TypeScript file here. The same file
feeds the video (with captions and chapters), the site's tutorial page, and the text agents read.

## What is where

- `sync-mac-iphone.ts`, `recovery-code.ts`, `work-on-first-computer.ts`, `rooms.ts`, `strict-rooms.ts`, `sign-ins-per-room.ts`, `links-without-tracking-codes.ts`,
  `forget-on-quit.ts`, `https-warning.ts`, `report-a-fault.ts`, `fill-your-address.ts`: the tutorials. A step is a
  list of beats; a beat is one sentence (`say`) and the action it names (`do`). `all.ts` lists them in order.
- `kit/`: the generic kit, from Lära (Apache-2.0, see `kit/LICENSE` and ro's `NOTICE`): the format, the
  pacing and captions, the narrator, the manifest, the pointer and ring, and the player.
- `world.ts`: ro's world. It starts the frame's own Vite dev server on a free loopback port, with the stage.
- `stage/`: what the browser shows. `mac.html` is ro on the Mac on a fake native side (`mac-bindings.ts` and
  `mac-world.ts`): two screens of ro's real components, Settings (any section) and the browser window's column with
  its room chip, room list and Edit Room beside a page, with the report sheet and the question before a room's
  sign-ins change over them. A tutorial picks the screen with `showMac(page, { screen, ... })`; `preload(page, { mac:
  true, linked: true })` starts the Mac linked to my-iphone; `preload(page, { group: true })` starts two Macs of one group,
  my-mac (the first computer) and my-laptop (`showLaptop`), with the recovery code answered by `mac-group.ts`; with `studio: true` my-studio is in the group too, and `showStudio` shows it once my-laptop is first, when my-mac says it is first too; with `awake: true` my-laptop finds my-mac on, and `mac-work.ts` answers
  the work one asks of the other (a third screen, `work`, is ro's real Work on an empty canvas; `firstMac` moves the work on). `phone.html` is ro's real iPhone chrome on its existing stand-in
  (`frame/src/app/mobile/mock.ts`). The two talk over a `BroadcastChannel` (`bus.ts`), as the devices
  would over Tailscale.
- `stage/pictures/`: hand-drawn stand-ins for screens that are not ro's (Tailscale, the App Store, TestFlight,
  the Camera, iOS Settings, GitHub's new issue page), and for the two of ro's own that macOS draws (a tab's menu, the
  Fill Address button over a page). No logo or artwork is copied; a grey box with the company's name stands in.
- `pictures.ts`: each picture's checked-on day and the public docs it was checked against.
- `freshness.ts`: a date older than 90 days fails the tests. Check the live screen and its docs, then change the date.
- `text.ts`: makes `docs/llms.txt`, `docs/llms-full.txt`, `docs/tutorials/<id>.md`, `docs/tutorials.html`
  and the "Let an agent walk you through it" block on `docs/sync.html`.
- `voice.ts`: the seam for a real voice. Not wired: a paid voice waits for the owner's yes.

Made-up names only: `my-mac`, `my-laptop`, `my-studio`, `my-iphone`, `example.ts.net`, `100.64.0.1`. A test fails on any other tailnet
name or 100.x address. Never record real data.

## Commands

Run from the repository root. WebKit for the frame's Playwright must be installed; set
`PLAYWRIGHT_BROWSERS_PATH` to where it is. Nothing here downloads a browser.

- `pnpm tutorials:test`: the kit's unit tests and the tutorials' checks, as plain data (under a second).
- `pnpm tutorials:types`: the type check.
- `pnpm tutorials:check`: the fast mode. Every tutorial plays on ro's screens in headless WebKit, no pacing,
  no recording (about 10 seconds). A changed screen fails here.
- `pnpm tutorials`: records every tutorial, paced, with silent narration and captions, into `tutorials/.out/`
  (git ignores it): `video.mp4` (`video.webm` without ffmpeg), `captions.vtt`, `chapters.vtt`,
  `still-NN.png`, `poster.png`, `say-NN.wav`, `manifest.json`, and `index.vtt`. About twelve minutes.
- `pnpm tutorials --site-stills`: also puts each step's still on the site, 640 wide, when under 150 KB.
- `pnpm tutorials --text`: rewrites the site's text from the tutorials. The tests fail until you do, after any
  change to a tutorial's words.

## Videos

Videos are not kept in git. Once hosted, each sits at `https://ro.hylla.io/tutorials/media/<id>/video.mp4`
with `captions.vtt` and `chapters.vtt` beside it.

## A real voice

Today the narration is silence as long as each sentence, so captions carry the words. A real voice costs money
per sentence and waits for the owner's yes. After that: write `voiceNarrator` in `voice.ts` (Lära's
`tutorials/rost-voice.ts` is the model), then, in a shell where `OPENROUTER_API_KEY` is set:

    pnpm tutorials --voice openrouter:hexgrad/kokoro-82m:af_heart --narrate-only
    pnpm tutorials --voice openrouter:hexgrad/kokoro-82m:af_heart

Each sentence is made once and cached in `tutorials/.cache/`; an unchanged sentence is never paid for again.

## A new tutorial

1. Write `<id>.ts` with `tutorial({...})`; add it to `all.ts`. One sentence per beat, at most 22 words.
2. A screen that is not ro's: draw it in `stage/pictures/<id>.html` (say "A drawing of ..." on it), add it to
   `pictures.ts` with today's date and the public doc you checked, cite that doc in the step's `sources`, and name
   every picture the step shows in its `pictures`, in order. The fast mode fails when a step shows one it does not
   name; the manifest records each one with its date.
3. A screen of ro's that the stage does not have yet: mount ro's real component in `stage/mac.ts` (or use the phone's
   stand-in), and answer each native command it calls in `stage/mac-world.ts`, as the Rust core does. The fast mode
   fails on a command with no answer.
4. Read the feature's code and docs first: every sentence must be true of ro today, in the UI's own words.
5. `pnpm tutorials:check`, then `pnpm tutorials --text`, then `pnpm tutorials:test`.
