// From hylla-io/lara at 525f58d, tutorials/format.ts (Apache-2.0: see tutorials/kit/LICENSE). Changed for ro: ro's devices (a desk stage and a phone stage); each tutorial carries the day it was checked, each step the public docs it rests on and the drawn picture it shows; no Try it link and no rebuilding flag.
/**
 * The tutorial format. One file a tutorial: tutorials/<id>.ts exports a Tutorial made with tutorial(). A step (a
 * chapter) is a list of beats; a beat is one sentence of narration (say) and the action that sentence names (do), on
 * the real page, through a Kit that makes it visible in a recording. Recording, a beat's action starts just after its
 * sentence starts, and the next sentence waits until the action has settled (timing.ts runBeat), so the screen shows
 * what is being said. The same beats run in the browser suite with no recording and no pacing, so a change to a screen
 * that breaks a tutorial fails the suite. The same sentences are the step's text on the site and in llms-full.txt.
 */
import type { Page } from "./pw.ts";
import type { Kit } from "./kit.ts";
import { sentencesOf } from "./timing.ts";

/** desk: the stage with ro on a Mac and wide pictures; phone: the stage with one phone. */
export type Device = "desk" | "phone";

export const VIEWPORTS: Readonly<Record<Device, { readonly width: number; readonly height: number }>> = {
  desk: { width: 1280, height: 960 },
  phone: { width: 560, height: 960 },
};

export type Act = (page: Page, kit: Kit) => Promise<void>;

export interface Beat {
  /** One sentence: short, one idea, common words. Spoken and shown as one caption. */
  readonly say: string;
  /** What the sentence names, done on screen as it is said. Ends with the screen in the state the sentence describes. */
  readonly do?: Act;
  /** Milliseconds to hold after the sentence (or its action) ends, to let a result be seen. */
  readonly hold?: number;
}

/** A public page a step rests on, and the day someone read it and found the step still true. */
export interface Source {
  readonly title: string;
  readonly url: string;
  /** YYYY-MM-DD. */
  readonly checkedOn: string;
}

export interface Step {
  /** The step's sentences, in order, each with its own action. */
  readonly beats: readonly Beat[];
  /** The public docs the step rests on, when it shows a screen that is not ro's. */
  readonly sources?: readonly Source[];
  /** The drawn pictures (pictures.ts) the step shows, in order, when it shows screens that are not ro's. Every one:
   *  the fast mode fails when the step shows a picture it does not name here. */
  readonly pictures?: readonly string[];
}

/** A step's whole narration: its sentences, in order. */
export function sayOf(step: Step): string {
  return step.beats.map((b) => b.say.trim()).join(" ");
}

/** What the world must hold for a tutorial. */
export interface WorldNeeds {
  /** The phone starts linked to the Mac (rooms' privacy and sign-ins show only on a linked phone). */
  readonly phonePaired?: boolean;
}

export interface Tutorial {
  readonly id: string;
  readonly title: string;
  /** One line for the list. */
  readonly summary: string;
  readonly device: Device;
  /** Where in ro this happens, in a person's words ("Settings › Sync on the Mac"). */
  readonly where: string;
  /** The day the steps were last checked against ro and the outside docs, YYYY-MM-DD. */
  readonly checkedOn: string;
  /** What the fixture world must hold. */
  readonly world?: WorldNeeds;
  /** Run before the recording's first chapter: open the stage. Not narrated. */
  readonly setup?: (page: Page, kit: Kit) => Promise<void>;
  /** Which step's last screen is the poster, from 1; the middle step by default. */
  readonly poster?: number;
  readonly steps: readonly Step[];
}

const ID = /^[a-z0-9][a-z0-9-]{1,40}$/;
export const ISO_DAY = /^\d{4}-(0[1-9]|1[0-2])-(0[1-9]|[12]\d|3[01])$/;

/** Checks a tutorial as it is defined, so a bad one fails at load, in the tests, before any browser runs. */
export function tutorial(t: Tutorial): Tutorial {
  if (!ID.test(t.id)) throw new Error("tutorials: the id " + JSON.stringify(t.id) + " is not plain lower-case words with hyphens");
  if (t.title.trim() === "" || t.summary.trim() === "" || t.where.trim() === "") throw new Error("tutorials: " + t.id + " needs a title, a summary and where it happens");
  if (!ISO_DAY.test(t.checkedOn)) throw new Error("tutorials: " + t.id + " checkedOn is not a day (YYYY-MM-DD)");
  if (t.steps.length === 0) throw new Error("tutorials: " + t.id + " has no steps");
  t.steps.forEach((s, i) => {
    if (s.beats.length === 0) throw new Error("tutorials: " + t.id + " step " + (i + 1) + " says nothing");
    s.beats.forEach((b, j) => {
      const where = t.id + " step " + (i + 1) + " beat " + (j + 1);
      if (sentencesOf(b.say).length !== 1) throw new Error("tutorials: " + where + " is not one sentence: " + JSON.stringify(b.say));
      if (b.say.includes("$")) throw new Error("tutorials: " + where + " has a dollar sign; say the words a voice says");
      if (b.hold !== undefined && !(b.hold >= 0)) throw new Error("tutorials: " + where + " holds a negative time");
    });
    for (const src of s.sources ?? []) {
      if (!/^https:\/\/[^\s]+$/.test(src.url) || src.title.trim() === "") throw new Error("tutorials: " + t.id + " step " + (i + 1) + " has a source without a title or an https address");
      if (!ISO_DAY.test(src.checkedOn)) throw new Error("tutorials: " + t.id + " step " + (i + 1) + " source checkedOn is not a day (YYYY-MM-DD)");
    }
    const pictures = s.pictures ?? [];
    if (pictures.length > 0 && (s.sources ?? []).length === 0) throw new Error("tutorials: " + t.id + " step " + (i + 1) + " shows a drawn picture but names no public doc it was checked against");
    if (new Set(pictures).size !== pictures.length) throw new Error("tutorials: " + t.id + " step " + (i + 1) + " names a picture twice");
  });
  if (t.poster !== undefined && (t.poster < 1 || t.poster > t.steps.length)) throw new Error("tutorials: " + t.id + " poster is not one of its steps");
  return t;
}

/** The step whose last screen is the poster, from 0. */
export function posterIndex(t: Tutorial): number {
  return t.poster !== undefined ? t.poster - 1 : Math.floor((t.steps.length - 1) / 2);
}
