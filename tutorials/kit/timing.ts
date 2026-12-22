// From hylla-io/lara at 525f58d, tutorials/timing.ts (Apache-2.0: see tutorials/kit/LICENSE). Changed for ro: SHA-256 from node:crypto, not Bun.
import { createHash } from "node:crypto";

/**
 * The pure parts of a tutorial's timeline: how long a narration takes when it is only estimated, how long a step is held
 * so its narration is heard to the end, chapters, captions as WebVTT, and the hash that says whether made media are
 * still the media of the script. No clock, no file, no browser here.
 */

/** The owner's speaking pace for the silent fake narration: about 165 words a minute. */
export const WORDS_PER_MINUTE = 165;

/** A short quiet after each step's last sentence, so one chapter never runs into the next. */
export const STEP_GAP_MS = 600;

/** The shortest a sentence is held, however few its words. */
export const MIN_SENTENCE_MS = 900;

/** Words as a reader counts them: runs of letters or digits, so "2x" is one and "—" is none. */
export function wordsIn(text: string): number {
  return (text.match(/[\p{L}\p{N}][\p{L}\p{N}'’.-]*/gu) ?? []).length;
}

/** How long a sentence takes to say at a pace, in whole milliseconds; never under MIN_SENTENCE_MS. */
export function estimateMs(text: string, wpm = WORDS_PER_MINUTE): number {
  if (!(wpm > 0)) throw new Error("tutorials: the pace must be above 0 words a minute");
  return Math.max(MIN_SENTENCE_MS, Math.round((wordsIn(text) * 60_000) / wpm));
}

/** A narration cut into sentences at ".", "!" or "?" followed by a space; each keeps its mark. */
export function sentencesOf(say: string): string[] {
  return say
    .trim()
    .split(/(?<=[.!?])\s+/)
    .map((s) => s.trim())
    .filter((s) => s !== "");
}

/** An action starts this long after its sentence starts: the words are heard first, then the hand moves. */
export const LEAD_MS = 300;

/** A short breath between two sentences of one step. */
export const BEAT_GAP_MS = 250;

/** When an action ends after its sentence, its result is held this long before the next sentence starts. */
export const SETTLE_MS = 450;

export interface BeatPace {
  /** When the action starts, from the beat's start. */
  readonly actionAtMs: number;
  /** When the beat's caption ends: its sentence's end, or the action's settled state when that comes later. */
  readonly cueEndMs: number;
  /** When the next beat may start. */
  readonly endMs: number;
}

/**
 * One beat's timeline, from its start: the sentence starts at 0, its action LEAD_MS later. The beat lasts its sentence
 * and the gap after it; an action that takes longer holds the sentence's caption until it has settled, and the next
 * sentence waits SETTLE_MS more, so the result is seen before it is talked past. A hold comes on top.
 */
export function paceBeat(o: { readonly audioMs: number; readonly actionMs: number | null; readonly holdMs?: number | undefined; readonly gapMs?: number | undefined; readonly leadMs?: number; readonly settleMs?: number }): BeatPace {
  const audio = Math.max(0, o.audioMs);
  const gap = Math.max(0, o.gapMs ?? BEAT_GAP_MS);
  const hold = Math.max(0, o.holdMs ?? 0);
  const lead = o.actionMs === null ? 0 : Math.max(0, o.leadMs ?? LEAD_MS);
  const actionEnd = o.actionMs === null ? 0 : lead + Math.max(0, o.actionMs);
  const late = actionEnd > audio;
  const cueEndMs = Math.max(audio, actionEnd);
  const endMs = Math.max(audio + gap, late ? actionEnd + Math.max(0, o.settleMs ?? SETTLE_MS) : 0) + hold;
  return { actionAtMs: lead, cueEndMs, endMs };
}

/** The clock a beat is played on: the page's when recording, a fake one in the tests. */
export interface BeatClock {
  now(): number;
  sleep(ms: number): Promise<void>;
}

export interface BeatRun extends Span {
  /** When the beat's caption ends (see paceBeat), on the clock. */
  readonly cueEndMs: number;
}

/**
 * Plays one beat. Paced: the sentence starts now (its audio is placed here in the video), the action LEAD_MS later, and
 * the beat ends as paceBeat says. Not paced (the browser suite): the action runs at once and nothing waits for time.
 * afterAct runs when the action has settled, before the wait: the step's still is taken there.
 */
export async function runBeat(o: {
  readonly paced: boolean;
  readonly clock: BeatClock;
  readonly audioMs: number;
  readonly act?: () => Promise<void>;
  readonly afterAct?: () => Promise<void>;
  readonly holdMs?: number;
  readonly gapMs?: number;
}): Promise<BeatRun> {
  const start = o.clock.now();
  if (!o.paced) {
    if (o.act) await o.act();
    if (o.afterAct) await o.afterAct();
    const end = o.clock.now();
    return { startMs: start, endMs: end, cueEndMs: end };
  }
  let actionMs: number | null = null;
  if (o.act) {
    await o.clock.sleep(LEAD_MS);
    const at = o.clock.now();
    await o.act();
    actionMs = o.clock.now() - at;
  }
  if (o.afterAct) await o.afterAct();
  const pace = paceBeat({ audioMs: o.audioMs, actionMs, holdMs: o.holdMs, gapMs: o.gapMs });
  const rest = start + pace.endMs - o.clock.now();
  if (rest > 0) await o.clock.sleep(rest);
  return { startMs: start, endMs: o.clock.now(), cueEndMs: start + pace.cueEndMs };
}

export interface Span {
  readonly startMs: number;
  readonly endMs: number;
}

export interface Cue extends Span {
  readonly text: string;
}

/** Captions: one a beat, from where its sentence starts to where its caption ends, never past the next beat's start. */
export function captionCues(beats: readonly { readonly say: string; readonly startMs: number; readonly cueEndMs: number }[]): Cue[] {
  return beats.map((b, i) => {
    const next = beats[i + 1]?.startMs ?? Infinity;
    const end = Math.min(b.cueEndMs, next);
    return { startMs: b.startMs, endMs: Math.max(end, b.startMs + 1), text: b.say.trim() };
  });
}

/** The sync mark's colour in one video frame: the first beat's (0), the second's (1), or neither (no mark, or a still). */
export function syncColourOf(r: number, g: number, b: number): 0 | 1 | null {
  if (r > 150 && g < 110 && b < 110) return 0;
  if (b > 150 && r < 110 && g < 110) return 1;
  return null;
}

/**
 * Where each beat starts in the video, in seconds: the frame where the sync mark first takes the next beat's colour.
 * Beats alternate the two colours, so the mark coming back in the same colour (a new page drawn mid-beat) is not a
 * new beat. Null when fewer beats are found than were played: the caller then keeps the clock's times.
 */
export function beatStartsFromMarks(frames: readonly { readonly t: number; readonly colour: 0 | 1 | null }[], beats: number): number[] | null {
  const out: number[] = [];
  for (const f of frames) {
    if (out.length === beats) break;
    if (f.colour === out.length % 2) out.push(f.t);
  }
  return out.length === beats ? out : null;
}

/** How long a video runs on after its last word (or its last action, when that ends later). */
export const END_TAIL_MS = 1200;

/** One beat as the video has it: where its sentence starts, how long the sentence is, and where its caption ends. */
export interface SpokenBeat {
  readonly startMs: number;
  readonly audioMs: number;
  readonly cueEndMs: number;
}

/**
 * Where the made video ends: END_TAIL_MS after the last word is said, or after the last action has settled when that is
 * later, so the video never runs on in silence on a still screen.
 */
export function videoEndMs(beats: readonly SpokenBeat[], tailMs = END_TAIL_MS): number {
  let last = 0;
  for (const b of beats) last = Math.max(last, b.startMs + Math.max(0, b.audioMs), b.cueEndMs);
  return last + tailMs;
}

/** A stretch with no voice in a video, from the end of one sentence to the start of the next (or to the video's end). */
export interface Quiet {
  readonly fromMs: number;
  readonly ms: number;
  /** The sentence it follows. */
  readonly after: number;
}

/** Every quiet stretch longer than minMs: an action shown with nothing said, which a person waits through. */
export function quietStretches(beats: readonly SpokenBeat[], endMs: number, minMs = 2500): Quiet[] {
  const out: Quiet[] = [];
  beats.forEach((b, i) => {
    const from = b.startMs + Math.max(0, b.audioMs);
    const to = beats[i + 1]?.startMs ?? endMs;
    if (to - from > minMs) out.push({ fromMs: from, ms: to - from, after: i });
  });
  return out;
}

/** A chapter's name: the step's first sentence, without its end mark, cut at a word near 60 characters. */
export function chapterTitle(say: string): string {
  const first = (sentencesOf(say)[0] ?? say).replace(/[.!?]$/, "");
  if (first.length <= 60) return first;
  const cut = first.slice(0, 60);
  return cut.slice(0, Math.max(cut.lastIndexOf(" "), 30)) + "…";
}

/** A WebVTT time: hours, minutes, seconds and milliseconds. */
export function vttTime(ms: number): string {
  const t = Math.max(0, Math.round(ms));
  const h = Math.floor(t / 3_600_000);
  const m = Math.floor((t % 3_600_000) / 60_000);
  const s = Math.floor((t % 60_000) / 1000);
  const f = t % 1000;
  const two = (n: number) => String(n).padStart(2, "0");
  return two(h) + ":" + two(m) + ":" + two(s) + "." + String(f).padStart(3, "0");
}

/** A cue's text may not hold a blank line or "-->"; both are made safe. */
function cueText(text: string): string {
  return text.replace(/-->/g, "→").replace(/\n\s*\n/g, "\n").trim();
}

/** A WebVTT file of the cues, in time order, each numbered. */
export function toVtt(cues: readonly Cue[]): string {
  const sorted = [...cues].sort((a, b) => a.startMs - b.startMs);
  const parts = sorted.map((c, i) => String(i + 1) + "\n" + vttTime(c.startMs) + " --> " + vttTime(c.endMs) + "\n" + cueText(c.text));
  return "WEBVTT\n\n" + parts.join("\n\n") + "\n";
}

/** Reads the cues back from WebVTT written by toVtt (and any plain WebVTT with numbered or unnumbered cues). */
export function parseVtt(text: string): Cue[] {
  if (!text.startsWith("WEBVTT")) throw new Error("tutorials: not WebVTT");
  const time = (t: string): number => {
    const m = /^(?:(\d+):)?(\d{2}):(\d{2})\.(\d{3})$/.exec(t.trim());
    if (m === null) throw new Error("tutorials: a bad WebVTT time " + JSON.stringify(t));
    return Number(m[1] ?? 0) * 3_600_000 + Number(m[2]) * 60_000 + Number(m[3]) * 1000 + Number(m[4]);
  };
  const out: Cue[] = [];
  for (const block of text.replace(/\r\n/g, "\n").split(/\n\n+/).slice(1)) {
    const lines = block.split("\n").filter((l) => l !== "");
    const at = lines.findIndex((l) => l.includes("-->"));
    if (at < 0) continue;
    const [a, b] = lines[at]!.split("-->");
    out.push({ startMs: time(a ?? ""), endMs: time((b ?? "").trim().split(/\s+/)[0] ?? ""), text: lines.slice(at + 1).join("\n") });
  }
  return out;
}

/** "1:05" for 65 seconds; for a person, never for a file. */
export function clock(ms: number): string {
  const s = Math.max(0, Math.round(ms / 1000));
  return Math.floor(s / 60) + ":" + String(s % 60).padStart(2, "0");
}

/** SHA-256 in hex of the script's own text and its narration: no date, no commit, no version. */
export function contentHash(scriptText: string, narration: readonly string[]): string {
  return createHash("sha256").update(JSON.stringify({ v: 1, script: scriptText.replace(/\r\n/g, "\n"), narration })).digest("hex");
}
