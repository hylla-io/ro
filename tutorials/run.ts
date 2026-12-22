// From hylla-io/lara at 525f58d, scripts/tutorials.ts (Apache-2.0: see tutorials/kit/LICENSE). Changed for ro: see below.
/**
 * Makes ro's tutorials from tutorials/*.ts: each one is played on ro's real screens in headless WebKit (the frame's
 * Playwright) on the tutorial stage, recorded, and paced to its narration. Adapted from Lära's scripts/tutorials.ts
 * (hylla-io/lara at 525f58d, Apache-2.0: see tutorials/kit/LICENSE): node in place of Bun, ro's world and site, no
 * Help catalog, no paid voice yet.
 *
 *   pnpm tutorials                     every tutorial, silent narration with captions, into tutorials/.out (git ignores it)
 *   pnpm tutorials --only rooms        some of them (ids, comma separated)
 *   pnpm tutorials --site-stills       also put each step's still on the site (docs/tutorials/<id>/), when it is small
 *   pnpm tutorials --text              only the site's text: llms.txt, llms-full.txt, the Markdown twins, tutorials.html,
 *                                      and the agent block on sync.html (no browser)
 *   pnpm tutorials --out <folder>      somewhere else
 *   pnpm tutorials --no-ffmpeg         keep Playwright's WebM, even when ffmpeg is on this Mac
 *   pnpm tutorials --voice <id>        a real voice: not wired yet (tutorials/voice.ts says what it needs)
 *
 * Per tutorial it writes <out>/<id>/: video (mp4 through ffmpeg, else webm), poster.png, still-NN.png, say-NN.wav,
 * captions.vtt, chapters.vtt and manifest.json; and <out>/index.vtt. Needs WebKit for the frame's Playwright: set
 * PLAYWRIGHT_BROWSERS_PATH where it is installed. It never downloads a browser.
 */
import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import { copyFile, mkdir, readdir, readFile, rename, rm, stat, writeFile } from "node:fs/promises";
import { delimiter, join } from "node:path";
import { pathToFileURL } from "node:url";
import { hashOf, type Listed, TUTORIALS } from "./all.ts";
import { posterIndex, sayOf, VIEWPORTS } from "./kit/format.ts";
import { type ChapterEntry, indexVtt, parseManifest, type TutorialManifest } from "./kit/manifest.ts";
import { type CachedNarrator, cachedNarrator, type Clip, fakeNarrator, memoryEdges, narrateAll, placeWavs } from "./kit/narration.ts";
import { type Played, playTutorial } from "./kit/play.ts";
import type { Browser, Page } from "./kit/pw.ts";
import { type BeatRun, beatStartsFromMarks, captionCues, chapterTitle, clock, quietStretches, type Span, syncColourOf, toVtt, videoEndMs } from "./kit/timing.ts";
import type { World } from "./kit/world-type.ts";
import { pictureById } from "./pictures.ts";
import { diskStills, siteFiles, stillPath } from "./text.ts";
import { keyIsSet, keyVariableOf, voiceNarrator } from "./voice.ts";
import { FRAME, ROOT, startWorld } from "./world.ts";

export const OUT_DIR = join(ROOT, "tutorials", ".out");
export const CACHE_DIR = join(ROOT, "tutorials", ".cache");
export const DOCS_DIR = join(ROOT, "docs");
/** A still goes on the site only below this size. */
export const STILL_BYTES = 150_000;

/** Every beat's sentence, in order over the whole tutorial. */
const allSays = (t: Listed["tutorial"]): string[] => t.steps.flatMap((s) => s.beats.map((b) => b.say));

interface Flags {
  readonly only: readonly string[] | null;
  readonly out: string;
  readonly voice: string | null;
  readonly narrateOnly: boolean;
  readonly text: boolean;
  readonly siteStills: boolean;
  readonly ffmpeg: boolean;
}

export function parseFlags(argv: readonly string[]): Flags {
  const value = (name: string): string | null => {
    const i = argv.indexOf(name);
    if (i < 0) return null;
    const v = argv[i + 1];
    if (v === undefined || v.startsWith("--")) throw new Error(name + " needs a value");
    return v;
  };
  const known = ["--only", "--out", "--voice", "--narrate-only", "--text", "--site-stills", "--no-ffmpeg"];
  for (const a of argv) if (a.startsWith("--") && !known.includes(a)) throw new Error("unknown option " + a);
  return {
    only: value("--only")?.split(",").map((s) => s.trim()).filter((s) => s !== "") ?? null,
    out: value("--out") ?? OUT_DIR,
    voice: value("--voice"),
    narrateOnly: argv.includes("--narrate-only"),
    text: argv.includes("--text"),
    siteStills: argv.includes("--site-stills"),
    ffmpeg: !argv.includes("--no-ffmpeg"),
  };
}

const say = (line: string) => console.log(line);

/** Runs a program to its end, keeping its output. */
function spawnAll(argv: readonly string[]): Promise<{ code: number; stdout: Uint8Array; stderr: string }> {
  return new Promise((done, fail) => {
    const child = spawn(argv[0]!, argv.slice(1), { stdio: ["ignore", "pipe", "pipe"] });
    const out: Buffer[] = [];
    const err: Buffer[] = [];
    child.stdout.on("data", (b: Buffer) => out.push(b));
    child.stderr.on("data", (b: Buffer) => err.push(b));
    child.on("error", fail);
    child.on("close", (code) => done({ code: code ?? 1, stdout: new Uint8Array(Buffer.concat(out)), stderr: Buffer.concat(err).toString("utf8") }));
  });
}

async function run(argv: readonly string[]): Promise<number> {
  const r = await spawnAll(argv);
  if (r.code !== 0) console.error(r.stderr.trim());
  return r.code;
}

function ffmpegPath(): string | null {
  for (const dir of (process.env.PATH ?? "").split(delimiter)) {
    const p = join(dir, "ffmpeg");
    if (dir !== "" && existsSync(p)) return p;
  }
  return null;
}

/** The sync mark's corner (kit.ts): read for the beats' times, then painted out of the made video. */
const MARK = { x: 3, y: 3, size: 6, cover: "delogo=x=1:y=1:w=12:h=12" };

/**
 * The sync mark in every frame of the recording, with the frame's time: its corner, averaged to one pixel, as raw RGB,
 * and each frame's time from showinfo. Null when ffmpeg cannot read it.
 */
async function syncFrames(ffmpeg: string, video: string): Promise<{ t: number; colour: 0 | 1 | null }[] | null> {
  const out = await spawnAll([ffmpeg, "-hide_banner", "-i", video, "-vf", "crop=" + MARK.size + ":" + MARK.size + ":" + MARK.x + ":" + MARK.y + ",scale=1:1:flags=area,showinfo", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
  if (out.code !== 0) return null;
  const px = out.stdout;
  const err = out.stderr;
  const times = [...err.matchAll(/pts_time:\s*([0-9.]+)/g)].map((m) => Number(m[1]));
  if (times.length * 3 !== px.length) return null;
  return times.map((t, i) => ({ t, colour: syncColourOf(px[i * 3]!, px[i * 3 + 1]!, px[i * 3 + 2]!) }));
}

/**
 * H.264 at a low frame rate: a screen of a UI changes little, so this is small and plays on every iPad. The video is cut
 * to durationMs, and the narration padded with quiet to the same length, so sound and picture end together.
 */
async function toMp4(ffmpeg: string, from: string, to: string, trimMs: number, durationMs: number, narration: readonly { file: string; atMs: number }[]): Promise<boolean> {
  const args = [ffmpeg, "-y", "-hide_banner", "-loglevel", "error", "-ss", (trimMs / 1000).toFixed(3), "-i", from];
  for (const n of narration) args.push("-i", n.file);
  const video = "[0:v]" + MARK.cover + "[vout]";
  if (narration.length > 0) {
    const parts = narration.map((n, i) => "[" + (i + 1) + ":a]adelay=" + Math.max(0, Math.round(n.atMs)) + ":all=1[a" + i + "]");
    const mix = narration.map((_, i) => "[a" + i + "]").join("") + "amix=inputs=" + narration.length + ":normalize=0:dropout_transition=0,apad=whole_dur=" + (durationMs / 1000).toFixed(3) + "[aout]";
    args.push("-filter_complex", [video, ...parts, mix].join(";"), "-map", "[vout]", "-map", "[aout]", "-c:a", "aac", "-b:a", "64k", "-ac", "1");
  } else args.push("-filter_complex", video, "-map", "[vout]", "-an");
  args.push("-t", (durationMs / 1000).toFixed(3), "-r", "12", "-c:v", "libx264", "-preset", "slow", "-crf", "31", "-tune", "stillimage", "-pix_fmt", "yuv420p", "-movflags", "+faststart", to);
  return (await run(args)) === 0;
}

/**
 * A step's narration as one file: each sentence's clip at its beat's start, quiet between, as the video shows it.
 * WAV is placed here; any other format through ffmpeg.
 */
async function stepAudio(ffmpeg: string | null, work: string, name: string, parts: readonly { clip: Clip; atMs: number }[]): Promise<{ file: string; ms: number }> {
  if (parts.every((p) => p.clip.ext === "wav")) {
    const placed = placeWavs(parts.map((p) => ({ audio: p.clip.audio, atMs: p.atMs })));
    await writeFile(join(work, name + ".wav"), placed.audio);
    return { file: name + ".wav", ms: placed.ms };
  }
  if (ffmpeg === null) throw new Error("a voiced recording needs ffmpeg to place each sentence at its beat");
  const ext = parts[0]!.clip.ext;
  const inputs: string[] = [];
  for (const [k, p] of parts.entries()) {
    const f = join(work, "." + name + "-" + k + "." + p.clip.ext);
    await writeFile(f, p.clip.audio);
    inputs.push("-i", f);
  }
  const delays = parts.map((p, k) => "[" + k + ":a]adelay=" + Math.max(0, Math.round(p.atMs)) + ":all=1[a" + k + "]");
  const mix = parts.map((_, k) => "[a" + k + "]").join("") + "amix=inputs=" + parts.length + ":normalize=0:dropout_transition=0[aout]";
  const out = join(work, name + "." + ext);
  const ok = (await run([ffmpeg, "-y", "-hide_banner", "-loglevel", "error", ...inputs, "-filter_complex", [...delays, mix].join(";"), "-map", "[aout]", "-ac", "1", out])) === 0;
  for (let k = 0; k < parts.length; k++) await rm(join(work, "." + name + "-" + k + "." + parts[k]!.clip.ext), { force: true });
  if (!ok) throw new Error("ffmpeg could not place the narration of " + name);
  const last = parts.at(-1)!;
  return { file: name + "." + ext, ms: Math.round(last.atMs + last.clip.ms) };
}

/** Each beat's start, caption end and end, and each step's span, on the video's own time where its sync mark says so. */
async function videoTimes(ffmpeg: string | null, played: Played): Promise<{ fromVideo: boolean; spans: Span[]; beats: BeatRun[][] }> {
  const flat = played.beats.flat();
  const frames = ffmpeg === null || played.videoPath === null ? null : await syncFrames(ffmpeg, played.videoPath);
  const starts = frames === null ? null : beatStartsFromMarks(frames, flat.length);
  if (starts === null) return { fromVideo: false, spans: [...played.spans], beats: played.beats.map((b) => [...b]) };
  const at = starts.map((s) => Math.round(s * 1000));
  let k = 0;
  const beats = played.beats.map((runs) =>
    runs.map((r) => {
      const i = k++;
      const start = at[i]!;
      const end = i + 1 < at.length ? at[i + 1]! : start + (r.endMs - r.startMs);
      return { startMs: start, cueEndMs: Math.min(end, start + (r.cueEndMs - r.startMs)), endMs: end };
    }),
  );
  return { fromVideo: true, spans: beats.map((b) => ({ startMs: b[0]!.startMs, endMs: b.at(-1)!.endMs })), beats };
}


async function record(browser: Browser, world: World, l: Listed, narrator: CachedNarrator, flags: Flags): Promise<TutorialManifest> {
  const t = l.tutorial;
  const work = join(flags.out, "." + t.id + ".making");
  await rm(work, { recursive: true, force: true });
  await mkdir(join(work, "video"), { recursive: true });
  // The narration first: each sentence's length is known before its beat is played.
  const clips: Clip[][] = [];
  for (const step of t.steps) {
    const said: Clip[] = [];
    for (const b of step.beats) said.push(await narrator.speak(b.say));
    clips.push(said);
  }
  const stills: string[] = [];
  const played = await playTutorial(browser, t, {
    world,
    paced: true,
    videoDir: join(work, "video"),
    sentenceMs: clips.map((c) => c.map((x) => x.ms)),
    afterStep: async (i: number, page: Page) => {
      const name = "still-" + String(i + 1).padStart(2, "0") + ".png";
      await page.screenshot({ path: join(work, name), type: "png" });
      stills.push(name);
    },
  });
  if (played.videoPath === null) throw new Error(t.id + ": no video was recorded");
  await copyFile(join(work, stills[posterIndex(t)]!), join(work, "poster.png"));
  const ffmpeg = flags.ffmpeg ? ffmpegPath() : null;
  // The video's own times for each beat, from its sync mark: the browser's recording can drop frames (a new page
  // loading), so the clock's times drift from the picture. Without ffmpeg, or with a mark not found, the clock's.
  const timed = await videoTimes(ffmpeg, played);
  if (!timed.fromVideo) say("note " + t.id + ": the sync mark was not found in every beat; captions follow the clock");
  const timeline = { spans: timed.spans, beats: timed.beats };
  // Where the video ends: a little after the last word; and the quiet stretches a person would wait through.
  const spoken = timeline.beats.flatMap((runs, i) => runs.map((r, j) => ({ startMs: r.startMs, audioMs: clips[i]![j]!.ms, cueEndMs: r.cueEndMs })));
  const endMs = videoEndMs(spoken);
  for (const q of quietStretches(spoken, endMs)) {
    const at = Math.max(0, (timeline.spans[0]?.startMs ?? 0) - 400);
    say("note " + t.id + ": " + (q.ms / 1000).toFixed(1) + " s with nothing said from " + ((q.fromMs - at) / 1000).toFixed(1) + " s, after \"" + chapterTitle(allSays(t)[q.after] ?? "") + "\"");
  }
  // Each step's narration, its sentences where their beats started.
  const audio: { file: string; ms: number }[] = [];
  for (const [i, runs] of timeline.beats.entries()) {
    const from = timeline.spans[i]!.startMs;
    audio.push(await stepAudio(ffmpeg, work, "say-" + String(i + 1).padStart(2, "0"), runs.map((r, j) => ({ clip: clips[i]![j]!, atMs: r.startMs - from }))));
  }
  // With ffmpeg: H.264, cut to just before the first step, the real narration inside it. Without: Playwright's WebM as it is.
  let trimMs = 0;
  let video: TutorialManifest["video"];
  const withVoice = narrator.voice !== "fake";
  if (ffmpeg !== null) {
    trimMs = Math.max(0, (timeline.spans[0]?.startMs ?? 0) - 400);
    const narration = withVoice ? timeline.spans.map((sp, i) => ({ file: join(work, audio[i]!.file), atMs: sp.startMs - trimMs })) : [];
    const ok = await toMp4(ffmpeg, played.videoPath, join(work, "video.mp4"), trimMs, endMs - trimMs, narration);
    if (!ok) throw new Error(t.id + ": ffmpeg failed; run with --no-ffmpeg to keep the WebM");
    video = { src: "video.mp4", type: "video/mp4", bytes: (await stat(join(work, "video.mp4"))).size, withNarration: withVoice };
  } else {
    await rename(played.videoPath, join(work, "video.webm"));
    video = { src: "video.webm", type: "video/webm", bytes: (await stat(join(work, "video.webm"))).size, withNarration: false };
  }
  await rm(join(work, "video"), { recursive: true, force: true });
  // A chapter ends where the video does, at the latest.
  const spans = timeline.spans.map((sp) => ({ startMs: sp.startMs - trimMs, endMs: Math.min(sp.endMs, ffmpeg !== null ? endMs : Infinity) - trimMs }));
  const chapters: ChapterEntry[] = t.steps.map((st, i) => ({
    title: chapterTitle(sayOf(st)), say: sayOf(st), startMs: spans[i]!.startMs, endMs: spans[i]!.endMs, still: stills[i]!, audio: audio[i]!.file, audioMs: audio[i]!.ms,
    ...(st.picture === undefined ? {} : { picture: { id: st.picture, checkedOn: pictureById(st.picture).checkedOn } }),
  }));
  const cues = captionCues(t.steps.flatMap((st, i) => st.beats.map((b, j) => ({ say: b.say, startMs: timeline.beats[i]![j]!.startMs - trimMs, cueEndMs: timeline.beats[i]![j]!.cueEndMs - trimMs }))));
  await writeFile(join(work, "captions.vtt"), toVtt(cues));
  // Chapters as WebVTT too, so a player's <track kind="chapters"> reads them.
  await writeFile(join(work, "chapters.vtt"), toVtt(chapters.map((c) => ({ startMs: c.startMs, endMs: c.endMs, text: c.title }))));
  const { width, height } = VIEWPORTS[t.device];
  const manifest = parseManifest({
    v: 1, id: t.id, number: l.number, title: t.title, summary: t.summary, device: t.device, checkedOn: t.checkedOn, width, height,
    hash: await hashOf(l), voice: narrator.voice, durationMs: ffmpeg !== null ? endMs - trimMs : (spans.at(-1)?.endMs ?? 0) + 700, video, poster: "poster.png", captions: "captions.vtt", chapters,
  });
  await writeFile(join(work, "manifest.json"), JSON.stringify(manifest, null, 2) + "\n");
  const dest = join(flags.out, t.id);
  await rm(dest, { recursive: true, force: true });
  await rename(work, dest);
  return manifest;
}


/** Every manifest in the folder, read back; a folder that does not read is left out with a line. */
async function readManifests(out: string): Promise<TutorialManifest[]> {
  const found: TutorialManifest[] = [];
  let names: string[] = [];
  try {
    names = await readdir(out);
  } catch {
    return [];
  }
  for (const n of names) {
    if (n.startsWith(".")) continue;
    try {
      found.push(parseManifest(JSON.parse(await readFile(join(out, n, "manifest.json"), "utf8"))));
    } catch {
      // Not a tutorial's folder.
    }
  }
  return found;
}

async function folderBytes(dir: string): Promise<number> {
  let n = 0;
  for (const e of await readdir(dir, { withFileTypes: true })) n += e.isDirectory() ? await folderBytes(join(dir, e.name)) : (await stat(join(dir, e.name))).size;
  return n;
}


/** The site's text, made from the tutorials and written into docs/. */
async function writeSite(): Promise<void> {
  const sync = await readFile(join(DOCS_DIR, "sync.html"), "utf8");
  for (const [name, text] of siteFiles(TUTORIALS, sync, diskStills(DOCS_DIR))) {
    await mkdir(join(DOCS_DIR, name, ".."), { recursive: true });
    await writeFile(join(DOCS_DIR, name), text);
    say("site: docs/" + name);
  }
}

/**
 * Each step's still, made small for the site: 640 points wide, few colours, PNG. One above STILL_BYTES stays off
 * the site, with a line saying so.
 */
async function siteStills(ffmpeg: string | null, out: string, manifests: readonly TutorialManifest[]): Promise<void> {
  if (ffmpeg === null) {
    say("site stills: skipped, ffmpeg is not on this Mac");
    return;
  }
  for (const m of manifests) {
    for (const [i, c] of m.chapters.entries()) {
      const to = join(DOCS_DIR, stillPath(m.id, i));
      await mkdir(join(to, ".."), { recursive: true });
      const ok = (await run([ffmpeg, "-y", "-hide_banner", "-loglevel", "error", "-i", join(out, m.id, c.still), "-vf", "scale=640:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=64[p];[b][p]paletteuse=dither=none", "-frames:v", "1", to])) === 0;
      const bytes = ok ? (await stat(to)).size : Infinity;
      if (!ok || bytes > STILL_BYTES) {
        await rm(to, { force: true });
        say("site still left out: " + m.id + " step " + (i + 1) + (ok ? " is " + Math.round(bytes / 1000) + " KB" : ": ffmpeg failed"));
      } else say("site still: docs/" + stillPath(m.id, i) + " (" + Math.round(bytes / 1000) + " KB)");
    }
  }
}

export async function main(argv: readonly string[]): Promise<number> {
  const flags = parseFlags(argv);
  if (flags.text) {
    await writeSite();
    return 0;
  }
  const chosen = TUTORIALS.filter((l) => flags.only === null || flags.only.includes(l.tutorial.id));
  if (flags.only !== null) for (const id of flags.only) if (!TUTORIALS.some((l) => l.tutorial.id === id)) throw new Error("no tutorial " + id);
  if (flags.narrateOnly && flags.voice === null) throw new Error("--narrate-only needs --voice");
  const clipsDir = join(CACHE_DIR, "clips");
  const narrator = flags.voice === null ? cachedNarrator(fakeNarrator(), clipsDir, memoryEdges()) : cachedNarrator(await voiceNarrator(flags.voice), clipsDir);
  if (flags.voice !== null) {
    const variable = keyVariableOf(flags.voice);
    await narrateAll(narrator, chosen.flatMap((l) => allSays(l.tutorial)), { variable, set: keyIsSet(variable, process.env) });
    if (flags.narrateOnly) return 0;
  }
  await mkdir(flags.out, { recursive: true });
  const { webkit } = (await import(pathToFileURL(join(FRAME, "node_modules", "playwright", "index.mjs")).href)) as { webkit: { launch(o: { headless: boolean }): Promise<Browser> } };
  const world = await startWorld();
  const browser = await webkit.launch({ headless: true });
  let failed = 0;
  try {
    for (const l of chosen) {
      const t0 = Date.now();
      try {
        const m = await record(browser, world, l, narrator, flags);
        say("made " + l.number + " " + m.id + ": " + clock(m.durationMs) + ", video " + (m.video!.bytes / 1e6).toFixed(2) + " MB, all " + ((await folderBytes(join(flags.out, m.id))) / 1e6).toFixed(2) + " MB (" + ((Date.now() - t0) / 1000).toFixed(0) + " s)");
      } catch (e) {
        failed++;
        say("FAIL " + l.number + " " + l.tutorial.id + ": " + (e instanceof Error ? e.message : String(e)));
      }
    }
  } finally {
    await browser.close();
    await world.stop();
  }
  const manifests = await readManifests(flags.out);
  await writeFile(join(flags.out, "index.vtt"), indexVtt(manifests));
  if (flags.siteStills) {
    await siteStills(flags.ffmpeg ? ffmpegPath() : null, flags.out, manifests);
    await writeSite();
  }
  const c = narrator.counts();
  say("narration: " + c.made + " sentences made, " + c.hits + " from the cache, voice " + narrator.voice);
  say("media: " + manifests.length + " tutorials, " + ((await folderBytes(flags.out)) / 1e6).toFixed(2) + " MB in " + flags.out);
  return failed === 0 ? 0 : 1;
}

if (process.argv[1] !== undefined && pathToFileURL(process.argv[1]).href === import.meta.url) {
  main(process.argv.slice(2)).then(
    (code) => process.exit(code),
    (e: unknown) => {
      console.error(e instanceof Error ? e.message : String(e));
      process.exit(2);
    },
  );
}
