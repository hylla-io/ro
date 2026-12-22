// From hylla-io/lara at 525f58d, tutorials/play.ts (Apache-2.0: see tutorials/kit/LICENSE). Changed for ro: the world is started once by the caller and shared; no touch, no user agent, no init scripts; a fixed locale; a still waits for the transitions in every frame.
/**
 * Plays one tutorial in a browser: its own world, its own context at the tutorial's device size, its setup, then each
 * step's beats. Recording (paced), each beat's action starts just after its sentence and the next sentence waits for it
 * (runBeat), the screen is kept at the end of each step as a still, and Playwright records the video. In the suite (not
 * paced) the beats run as fast as the page lets them, and a failure names the step and the beat.
 */
import type { Browser, Page } from "./pw.ts";
import { sayOf, type Tutorial, VIEWPORTS } from "./format.ts";
import { createKit } from "./kit.ts";
import { type BeatClock, type BeatRun, BEAT_GAP_MS, runBeat, sentencesOf, type Span, STEP_GAP_MS } from "./timing.ts";
import type { World } from "./world-type.ts";

export interface PlayOptions {
  /** The running world (ro's pages on a fixture); one serves every tutorial of a run. */
  readonly world: World;
  readonly paced: boolean;
  /** Record the video into this folder (paced runs only). */
  readonly videoDir?: string;
  /** Each beat's sentence length, by step then beat; recording waits for it. */
  readonly sentenceMs?: readonly (readonly number[])[];
  /** Called at the end of each step's actions, before its wait: the still is taken here. */
  readonly afterStep?: (index: number, page: Page) => Promise<void>;
  readonly colorScheme?: "light" | "dark";
  /** Given the page as soon as it is made: the suite watches it for errors. */
  readonly onPage?: (page: Page) => void;
}

export interface Played {
  /** Each step's start and end, from the video's first frame. */
  readonly spans: readonly Span[];
  /** Each beat's start, caption end and end, by step, from the video's first frame. */
  readonly beats: readonly (readonly BeatRun[])[];
  readonly videoPath: string | null;
}

export class StepError extends Error {}

/** "step 3 (Tap Convert)": a failure's place, in the tutorial's own words. */
export function stepName(t: Tutorial, i: number): string {
  const step = t.steps[i];
  const first = sentencesOf(step === undefined ? "" : sayOf(step))[0] ?? "";
  return "step " + (i + 1) + " (" + (first.length > 50 ? first.slice(0, 50) + "…" : first) + ")";
}

/** Runs in the page: resolves when the drawing layer's fades have ended. */
async function settleLayer(): Promise<void> {
  const layer = document.getElementById("tut-layer");
  if (!layer) return;
  const fades = document.getAnimations().filter((a) => {
    const target = (a.effect as KeyframeEffect | null)?.target ?? null;
    return target !== null && layer.contains(target);
  });
  await Promise.all(fades.map((a) => a.finished.catch(() => undefined)));
}

/**
 * Runs in each frame: resolves when the page's own transitions and animations have ended (a switch's knob, a dialog
 * fading in), so a still shows where they end. One that repeats, or runs long, is not waited for past a second.
 */
async function settlePage(): Promise<void> {
  // Two frames first: a change made just now starts its transition at the next style pass.
  await new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done())));
  const ending = document.getAnimations().filter((a) => a.playState === "running" && Number.isFinite(a.effect?.getComputedTiming().endTime ?? Infinity));
  await Promise.race([Promise.all(ending.map((a) => a.finished.catch(() => undefined))), new Promise((done) => setTimeout(done, 1000))]);
}

/** Runs in the page: hides what the drawing layer shows at once, and says which were shown. */
function hideLayer(): string[] {
  const shown: string[] = [];
  for (const id of ["tut-ring", "tut-dot", "tut-chip", "tut-sync"]) {
    const e = document.getElementById(id);
    if (e === null || e.style.opacity === "0" || (e.style.opacity === "" && id !== "tut-sync")) continue;
    shown.push(id);
    e.style.transition = "none";
    e.style.opacity = "0";
  }
  return shown;
}

/** Runs in the page: shows again what hideLayer hid, without a fade. */
function showLayer(ids: string[]): void {
  for (const id of ids) {
    const e = document.getElementById(id);
    if (e === null) continue;
    e.style.opacity = "1";
    void e.offsetWidth;
    e.style.transition = id === "tut-dot" ? "left .45s ease, top .45s ease, opacity .2s, transform .12s" : "opacity .2s";
  }
}

export async function playTutorial(browser: Browser, t: Tutorial, options: PlayOptions): Promise<Played> {
  const world = options.world;
  const viewport = VIEWPORTS[t.device];
  const recording = options.paced && options.videoDir !== undefined;
  const ctx = await browser.newContext({
    viewport,
    deviceScaleFactor: recording ? 1 : 2,
    colorScheme: options.colorScheme ?? "light",
    locale: "en-US",
    reducedMotion: "no-preference",
    ...(recording ? { recordVideo: { dir: options.videoDir!, size: viewport } } : {}),
  });
  try {
    const page = await ctx.newPage();
    options.onPage?.(page);
    const t0 = Date.now();
    const kit = createKit(page, { base: world.base, device: t.device, paced: options.paced });
    if (t.setup) {
      try {
        await t.setup(page, kit);
      } catch (e) {
        throw new StepError("setup: " + (e instanceof Error ? e.message : String(e)));
      }
    }
    // The first screen, settled, before the first sentence: the video's first frames (just before it) show it, not the
    // page the setup passed through.
    if (recording) {
      await page.evaluate(() => new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done()))));
      await page.waitForTimeout(700);
    }
    const spans: Span[] = [];
    const beats: BeatRun[][] = [];
    const clock: BeatClock = { now: () => Date.now() - t0, sleep: (ms) => page.waitForTimeout(ms) };
    let serial = 0;
    for (const [i, step] of t.steps.entries()) {
      const runs: BeatRun[] = [];
      for (const [j, beat] of step.beats.entries()) {
        const last = j === step.beats.length - 1;
        const act = beat.do;
        // A new sentence starts clean: a ring from the last one would mark what is no longer being said.
        await kit.rest();
        await kit.mark(serial++);
        try {
          runs.push(
            await runBeat({
              paced: options.paced,
              clock,
              audioMs: options.sentenceMs?.[i]?.[j] ?? 0,
              ...(act === undefined ? {} : { act: () => act(page, kit) }),
              ...(last && options.afterStep
                ? {
                    afterAct: async () => {
                      // A still shows the step's end: the ring and the dot fade out first (their transitions are what is awaited).
                      // A still shows the step's end without the drawing layer; a ring that marks the sentence comes back after.
                      const shown = options.paced ? await page.evaluate(hideLayer).catch(() => []) : [];
                      if (options.paced) await page.evaluate(settleLayer).catch(() => undefined);
                      if (options.paced) for (const frame of page.frames()) await frame.evaluate(settlePage).catch(() => undefined);
                      await options.afterStep!(i, page);
                      if (shown.length > 0) await page.evaluate(showLayer, shown).catch(() => undefined);
                    },
                  }
                : {}),
              holdMs: beat.hold ?? 0,
              gapMs: last ? STEP_GAP_MS : BEAT_GAP_MS,
            }),
          );
        } catch (e) {
          throw new StepError(stepName(t, i) + (step.beats.length > 1 ? " beat " + (j + 1) : "") + ": " + (e instanceof Error ? e.message : String(e)));
        }
      }
      beats.push(runs);
      spans.push({ startMs: runs[0]!.startMs, endMs: runs.at(-1)!.endMs });
    }
    // The recording runs on past the end the made video is cut to (scripts/tutorials.ts: the last word and a little more).
    if (recording) await page.waitForTimeout(900);
    const video = page.video();
    await ctx.close();
    return { spans, beats, videoPath: video === null ? null : await video.path() };
  } finally {
    await ctx.close().catch(() => undefined);
  }
}
