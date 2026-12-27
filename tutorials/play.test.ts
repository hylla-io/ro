/**
 * The fast mode: every tutorial played on ro's real screens in headless WebKit, with no pacing and no recording, so a
 * changed screen breaks this test and not a video. Needs WebKit for the frame's Playwright (PLAYWRIGHT_BROWSERS_PATH
 * where it is installed). Run: pnpm tutorials:check
 */
import assert from "node:assert/strict";
import { join } from "node:path";
import { after, before, test } from "node:test";
import { pathToFileURL } from "node:url";
import { TUTORIALS } from "./all.ts";
import { playTutorial, stepName } from "./kit/play.ts";
import { takeShown } from "./scenes.ts";
import type { Browser, Page } from "./kit/pw.ts";
import type { World } from "./kit/world-type.ts";
import { FRAME, startWorld } from "./world.ts";

/** WebKit's notice, not a throw: a screen that goes out of sight changed its size twice in one frame, and the rest waits for the next. */
const NOTICE = "ResizeObserver loop completed with undelivered notifications.";

let world: World;
let browser: Browser;

before(async () => {
  world = await startWorld();
  const { webkit } = (await import(pathToFileURL(join(FRAME, "node_modules", "playwright", "index.mjs")).href)) as { webkit: { launch(o: { headless: boolean }): Promise<Browser> } };
  browser = await webkit.launch({ headless: true });
});

after(async () => {
  await browser?.close();
  await world?.stop();
});

for (const l of TUTORIALS) {
  test(l.number + " " + l.tutorial.id + " plays on ro's screens", async () => {
    const errors: string[] = [];
    let page: Page | null = null;
    await playTutorial(browser, l.tutorial, {
      world,
      paced: false,
      onPage: (p) => {
        page = p;
        p.on("pageerror", (e) => {
          if (e.message !== NOTICE) errors.push(e.message);
        });
      },
      afterStep: async (i) => {
        // A step names every drawn picture it shows, so its manifest and its sources cover each one.
        const p = page as Page | null;
        if (p !== null) assert.deepEqual([...new Set(await takeShown(p))], [...(l.tutorial.steps[i]!.pictures ?? [])], stepName(l.tutorial, i) + " shows other pictures than it names");
        // Every native command the Mac's screens asked for has a fake, so none answered "nothing" by accident.
        const macs = (page as Page | null)?.frames().filter((f) => f.url().includes("/tutorial/mac.html")) ?? [];
        const unknown = (await Promise.all(macs.map((f) => f.evaluate(() => (window as unknown as { __tutUnknown?: string[] }).__tutUnknown ?? [])))).flat();
        assert.deepEqual(unknown, [], "the Mac's screens asked native for commands the stage does not fake");
      },
    });
    assert.deepEqual(errors, [], "the pages threw");
  });
}
