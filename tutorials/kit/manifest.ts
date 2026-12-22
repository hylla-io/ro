// From hylla-io/lara at 525f58d, tutorials/manifest.ts (Apache-2.0: see tutorials/kit/LICENSE). Changed for ro: devices desk and phone; a checked-on day per tutorial and per drawn picture; WebP stills; ro's command and media path.
/**
 * What the recorder writes beside each tutorial's media, and what the player and the checks read back: the manifest
 * (JSON), and one index carried as a WebVTT metadata cue, so a page can read it through a <track> element with no fetch.
 */
import { clock } from "./timing.ts";

export const MANIFEST_VERSION = 1;

export interface ChapterEntry {
  readonly title: string;
  readonly say: string;
  readonly startMs: number;
  readonly endMs: number;
  /** The screen at the end of the step, a JPEG beside the manifest. */
  readonly still: string;
  /** The step's narration, a file beside the manifest, and its length. */
  readonly audio: string;
  readonly audioMs: number;
  /** The first drawn picture the step shows (a screen that is not ro's), and the day it was checked (YYYY-MM-DD). */
  readonly picture?: PictureEntry;
  /** Every drawn picture the step shows, in order, each with its day; picture is the first of them. */
  readonly pictures?: readonly PictureEntry[];
}

export interface PictureEntry {
  readonly id: string;
  readonly checkedOn: string;
}

/** A step's pictures as the recorder writes them into its chapter: none, or all of them, the first also as picture. */
export function pictureEntries(ids: readonly string[] | undefined, checkedOn: (id: string) => string): Pick<ChapterEntry, "picture" | "pictures"> {
  if (ids === undefined || ids.length === 0) return {};
  const pictures = ids.map((id) => ({ id, checkedOn: checkedOn(id) }));
  return { picture: pictures[0]!, pictures };
}

export interface VideoEntry {
  readonly src: string;
  readonly type: string;
  readonly bytes: number;
  /** True when the narration is inside the video (the ffmpeg path); else it plays from the chapters' audio. */
  readonly withNarration: boolean;
}

export interface TutorialManifest {
  readonly v: 1;
  readonly id: string;
  /** Its place in the list, from 1. */
  readonly number: number;
  readonly title: string;
  readonly summary: string;
  readonly device: "desk" | "phone";
  /** The day the steps were last checked against ro and the outside services' own docs (YYYY-MM-DD). */
  readonly checkedOn: string;
  readonly width: number;
  readonly height: number;
  /** The hash of the script and its narration (timing.ts contentHash); the media are stale when it differs. */
  readonly hash: string;
  /** "fake" when the narration is silence. */
  readonly voice: string;
  readonly durationMs: number;
  readonly video: VideoEntry | null;
  readonly poster: string;
  readonly captions: string;
  readonly chapters: readonly ChapterEntry[];
}

const ISO_DAY = /^\d{4}-\d{2}-\d{2}$/;
const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null && !Array.isArray(v);
const str = (o: Record<string, unknown>, k: string): string => {
  const v = o[k];
  if (typeof v !== "string") throw new Error("tutorials: the manifest's " + k + " is not text");
  return v;
};
const num = (o: Record<string, unknown>, k: string): number => {
  const v = o[k];
  if (typeof v !== "number" || !Number.isFinite(v) || v < 0) throw new Error("tutorials: the manifest's " + k + " is not a number");
  return v;
};
/** A file beside the manifest: a plain name, no folder, no way up. */
const fileName = (o: Record<string, unknown>, k: string): string => {
  const v = str(o, k);
  if (!/^[a-z0-9][a-z0-9.-]*\.(webm|mp4|jpg|png|webp|vtt|wav|mp3|m4a)$/.test(v)) throw new Error("tutorials: the manifest's " + k + " is not a plain file name: " + v);
  return v;
};

export function parseManifest(value: unknown): TutorialManifest {
  if (!isObj(value) || value.v !== MANIFEST_VERSION) throw new Error("tutorials: not a version 1 tutorial manifest");
  const device = value.device;
  if (device !== "desk" && device !== "phone") throw new Error("tutorials: the manifest's device is not desk or phone");
  const checkedOn = str(value, "checkedOn");
  if (!ISO_DAY.test(checkedOn)) throw new Error("tutorials: the manifest's checkedOn is not a day (YYYY-MM-DD)");
  const id = str(value, "id");
  if (!/^[a-z0-9][a-z0-9-]*$/.test(id)) throw new Error("tutorials: the manifest's id is not plain: " + id);
  if (!/^[0-9a-f]{64}$/.test(str(value, "hash"))) throw new Error("tutorials: the manifest's hash is not SHA-256 hex");
  const v = value.video;
  let video: VideoEntry | null = null;
  if (v !== null) {
    if (!isObj(v)) throw new Error("tutorials: the manifest's video is not an object");
    const type = str(v, "type");
    if (type !== "video/webm" && type !== "video/mp4") throw new Error("tutorials: the video is not WebM or MP4");
    video = { src: fileName(v, "src"), type, bytes: num(v, "bytes"), withNarration: v.withNarration === true };
  }
  if (!Array.isArray(value.chapters) || value.chapters.length === 0) throw new Error("tutorials: the manifest has no chapters");
  const chapters = value.chapters.map((c): ChapterEntry => {
    if (!isObj(c)) throw new Error("tutorials: a chapter is not an object");
    const base = { title: str(c, "title"), say: str(c, "say"), startMs: num(c, "startMs"), endMs: num(c, "endMs"), still: fileName(c, "still"), audio: fileName(c, "audio"), audioMs: num(c, "audioMs") };
    const entry = (p: unknown): PictureEntry => {
      if (!isObj(p) || !/^[a-z0-9][a-z0-9-]*$/.test(str(p, "id")) || !ISO_DAY.test(str(p, "checkedOn"))) throw new Error("tutorials: a chapter's picture is not an id and a day");
      return { id: str(p, "id"), checkedOn: str(p, "checkedOn") };
    };
    let ch: ChapterEntry = base;
    if (c.picture !== undefined) ch = { ...ch, picture: entry(c.picture) };
    if (c.pictures !== undefined) {
      if (!Array.isArray(c.pictures)) throw new Error("tutorials: a chapter's pictures are not a list");
      const pictures = c.pictures.map(entry);
      const first = pictures[0];
      if (first !== undefined && (ch.picture?.id !== first.id || ch.picture.checkedOn !== first.checkedOn)) throw new Error("tutorials: a chapter's picture is not the first of its pictures");
      ch = { ...ch, pictures };
    }
    if (ch.endMs < ch.startMs) throw new Error("tutorials: a chapter ends before it starts");
    return ch;
  });
  for (let i = 1; i < chapters.length; i++) if (chapters[i]!.startMs < chapters[i - 1]!.endMs - 1) throw new Error("tutorials: chapters overlap");
  return {
    v: 1,
    id,
    number: num(value, "number"),
    title: str(value, "title"),
    summary: str(value, "summary"),
    device,
    checkedOn,
    width: num(value, "width"),
    height: num(value, "height"),
    hash: str(value, "hash"),
    voice: str(value, "voice"),
    durationMs: num(value, "durationMs"),
    video,
    poster: fileName(value, "poster"),
    captions: fileName(value, "captions"),
    chapters,
  };
}

/** The tutorial as its script stands now, for the check. */
export interface ScriptNow {
  readonly number: number;
  readonly id: string;
  readonly title: string;
  readonly hash: string;
}

/**
 * Why the made media do not match the scripts, one line each, or nothing. No media at all is not a fault (they are
 * made at build); once any are there, each script needs its own, made from its text as it is now.
 */
export function staleLines(scripts: readonly ScriptNow[], made: ReadonlyMap<string, TutorialManifest>): string[] {
  if (made.size === 0) return [];
  const out: string[] = [];
  for (const s of scripts) {
    const m = made.get(s.id);
    const name = "tutorial " + s.number + " (" + s.title + ")";
    if (m === undefined) out.push(name + " has no media: run pnpm tutorials");
    else if (m.hash !== s.hash) out.push(name + " is out of date: run pnpm tutorials");
  }
  for (const id of made.keys()) if (!scripts.some((s) => s.id === id)) out.push("media for " + id + " have no script any more: run pnpm tutorials");
  return out;
}

/** What a page needs of one tutorial, paths under the media folder. */
export interface HelpEntry {
  readonly id: string;
  readonly durationMs: number;
  readonly length: string;
  readonly voice: string;
  readonly poster: string;
  readonly captions: string;
  readonly video: { readonly src: string; readonly type: string; readonly withNarration: boolean } | null;
  readonly chapters: readonly { readonly title: string; readonly startMs: number; readonly endMs: number; readonly still: string; readonly audio: string; readonly audioMs: number }[];
}

/** Where the media sit beside the site's pages once they are hosted (not in git). */
export const MEDIA_URL = "tutorials/media/";

export function helpEntry(m: TutorialManifest): HelpEntry {
  const at = (f: string) => MEDIA_URL + m.id + "/" + f;
  return {
    id: m.id,
    durationMs: m.durationMs,
    length: clock(m.durationMs),
    voice: m.voice,
    poster: at(m.poster),
    captions: at(m.captions),
    video: m.video === null ? null : { src: at(m.video.src), type: m.video.type, withNarration: m.video.withNarration },
    chapters: m.chapters.map((c) => ({ title: c.title, startMs: c.startMs, endMs: c.endMs, still: at(c.still), audio: at(c.audio), audioMs: c.audioMs })),
  };
}

/** The index: one metadata cue holding every made tutorial, as JSON. */
export function indexVtt(manifests: readonly TutorialManifest[]): string {
  const sorted = [...manifests].sort((a, b) => a.number - b.number);
  const json = JSON.stringify({ v: 1, tutorials: sorted.map(helpEntry) });
  // A cue's text may not hold "-->" or a blank line; JSON.stringify writes neither unless a title holds "-->".
  return "WEBVTT\n\n1\n00:00:00.000 --> 99:00:00.000\n" + json.replace(/-->/g, "--\\u003e") + "\n";
}
