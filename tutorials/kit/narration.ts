// From hylla-io/lara at 525f58d, tutorials/narration.ts (Apache-2.0: see tutorials/kit/LICENSE). Changed for ro: SHA-256 and ids from node:crypto, not Bun; the command named is ro's.
/**
 * Narration for tutorials, behind one interface: a Narrator says one sentence and gives its audio and length. The fake
 * says nothing: silence as long as the sentence would take at the owner's pace, so the whole pipeline runs with no
 * call and no cost. ro has no real voice yet: a paid voice waits for the owner's yes, and plugs in here as one more
 * Narrator (see tutorials/README.md). Both sit behind a cache keyed on the sentence's text and the voice, so a sentence that
 * did not change is never made, or paid for, twice.
 */
import { createHash, randomUUID } from "node:crypto";
import { mkdir, readFile, rename, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { estimateMs, WORDS_PER_MINUTE } from "./timing.ts";

export type AudioExt = "wav" | "mp3" | "m4a";

export const AUDIO_TYPES: Readonly<Record<AudioExt, string>> = { wav: "audio/wav", mp3: "audio/mpeg", m4a: "audio/mp4" };

export interface Clip {
  readonly audio: Uint8Array;
  readonly ms: number;
  readonly ext: AudioExt;
}

export interface Joined {
  readonly audio: Uint8Array;
  readonly ext: AudioExt;
  readonly ms: number;
  /** Each part's length inside the joined audio, in order. */
  readonly partMs: readonly number[];
}

export interface Narrator {
  /** The voice's id, such as "provider:model:voice"; "fake" for the silent narrator. */
  readonly voice: string;
  speak(sentence: string): Promise<Clip>;
  /** Joins one step's sentence clips into one file. */
  join(clips: readonly Clip[]): Promise<Joined>;
}

// ---- WAV, enough for silence and joining ----------------------------------------------------------

/** The fake's format: 8,000 samples a second, one channel, 8 bits; silence is 0x80. Small, and every browser plays it. */
export const FAKE_RATE = 8000;

export function wavBytes(pcm: Uint8Array, rate = FAKE_RATE, bits: 8 | 16 = 8, channels = 1): Uint8Array {
  const out = new Uint8Array(44 + pcm.length);
  const v = new DataView(out.buffer);
  const put = (at: number, s: string) => {
    for (let i = 0; i < 4; i++) out[at + i] = s.charCodeAt(i);
  };
  const block = (channels * bits) / 8;
  put(0, "RIFF");
  v.setUint32(4, 36 + pcm.length, true);
  put(8, "WAVE");
  put(12, "fmt ");
  v.setUint32(16, 16, true);
  v.setUint16(20, 1, true);
  v.setUint16(22, channels, true);
  v.setUint32(24, rate, true);
  v.setUint32(28, rate * block, true);
  v.setUint16(32, block, true);
  v.setUint16(34, bits, true);
  put(36, "data");
  v.setUint32(40, pcm.length, true);
  out.set(pcm, 44);
  return out;
}

export function silenceWav(ms: number, rate = FAKE_RATE): Uint8Array {
  return wavBytes(new Uint8Array(Math.max(0, Math.round((ms * rate) / 1000))).fill(0x80), rate);
}

interface WavInfo {
  readonly rate: number;
  readonly bits: number;
  readonly channels: number;
  readonly data: Uint8Array;
}

export function readWav(bytes: Uint8Array): WavInfo {
  const v = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const tag = (at: number) => String.fromCharCode(...bytes.subarray(at, at + 4));
  if (bytes.length < 12 || tag(0) !== "RIFF" || tag(8) !== "WAVE") throw new Error("tutorials: not a WAV file");
  let fmt: Omit<WavInfo, "data"> | null = null;
  for (let at = 12; at + 8 <= bytes.length; ) {
    const id = tag(at);
    const size = v.getUint32(at + 4, true);
    if (id === "fmt ") fmt = { channels: v.getUint16(at + 10, true), rate: v.getUint32(at + 12, true), bits: v.getUint16(at + 22, true) };
    if (id === "data") {
      if (fmt === null) throw new Error("tutorials: WAV data before its format");
      return { ...fmt, data: bytes.subarray(at + 8, Math.min(bytes.length, at + 8 + size)) };
    }
    at += 8 + size + (size % 2);
  }
  throw new Error("tutorials: a WAV file without data");
}

export function wavMs(bytes: Uint8Array): number {
  const w = readWav(bytes);
  return Math.round((w.data.length * 1000) / (w.rate * w.channels * (w.bits / 8)));
}

/** PCM joined; every part must share one format. */
export function joinWavs(parts: readonly Uint8Array[]): Joined {
  if (parts.length === 0) throw new Error("tutorials: nothing to join");
  const infos = parts.map(readWav);
  const f = infos[0]!;
  if (infos.some((w) => w.rate !== f.rate || w.bits !== f.bits || w.channels !== f.channels)) throw new Error("tutorials: WAV parts in different formats");
  const pcm = new Uint8Array(infos.reduce((n, w) => n + w.data.length, 0));
  let at = 0;
  for (const w of infos) {
    pcm.set(w.data, at);
    at += w.data.length;
  }
  const audio = wavBytes(pcm, f.rate, f.bits as 8 | 16, f.channels);
  const partMs = parts.map(wavMs);
  return { audio, ext: "wav", ms: wavMs(audio), partMs };
}

/**
 * Clips placed at their offsets in one WAV, quiet between and before: a step's sentences where their beats started.
 * Every clip must share one format; a clip placed before the last one ends overlaps nothing (it starts after it).
 */
export function placeWavs(parts: readonly { readonly audio: Uint8Array; readonly atMs: number }[]): Joined {
  if (parts.length === 0) throw new Error("tutorials: nothing to place");
  const infos = parts.map((p) => readWav(p.audio));
  const f = infos[0]!;
  if (infos.some((w) => w.rate !== f.rate || w.bits !== f.bits || w.channels !== f.channels)) throw new Error("tutorials: WAV parts in different formats");
  const block = (f.bits / 8) * f.channels;
  const bytesAt = (ms: number) => Math.max(0, Math.round((ms * f.rate) / 1000)) * block;
  let end = 0;
  const at: number[] = [];
  infos.forEach((w, i) => {
    const from = Math.max(bytesAt(parts[i]!.atMs), end);
    at.push(from);
    end = from + w.data.length;
  });
  const pcm = new Uint8Array(end).fill(f.bits === 8 ? 0x80 : 0);
  infos.forEach((w, i) => pcm.set(w.data, at[i]!));
  const audio = wavBytes(pcm, f.rate, f.bits as 8 | 16, f.channels);
  return { audio, ext: "wav", ms: wavMs(audio), partMs: parts.map((p) => wavMs(p.audio)) };
}

// ---- the fake ------------------------------------------------------------------------------------

/**
 * Silence as long as the sentence would take at the pace: what the recorder uses unless a voice is asked for. With
 * lengthOf, a sentence a voice has said already is as long as that voice said it, so a silent recording is paced as
 * the voiced one will be.
 */
export function fakeNarrator(wpm = WORDS_PER_MINUTE, lengthOf?: (sentence: string) => Promise<number | null>): Narrator {
  return {
    voice: "fake",
    async speak(sentence) {
      const audio = silenceWav((await lengthOf?.(sentence)) ?? estimateMs(sentence, wpm));
      return { audio, ms: wavMs(audio), ext: "wav" };
    },
    async join(clips) {
      return joinWavs(clips.map((c) => c.audio));
    },
  };
}

// ---- the cache -----------------------------------------------------------------------------------

/** Change when a key's inputs change meaning. */
const KEY_VERSION = 1;

/** The cache key: the voice and the sentence as written. Only a changed sentence, or another voice, makes a new clip. */
export function narrationKey(voice: string, sentence: string): string {
  return createHash("sha256").update(JSON.stringify({ v: KEY_VERSION, voice, text: sentence.trim() })).digest("hex");
}

export interface CacheEdges {
  read(path: string): Promise<Uint8Array | null>;
  write(path: string, bytes: Uint8Array): Promise<void>;
}

export const diskEdges: CacheEdges = {
  async read(path) {
    try {
      return new Uint8Array(await readFile(path));
    } catch {
      return null;
    }
  },
  async write(path, bytes) {
    await mkdir(join(path, ".."), { recursive: true });
    const aside = path + ".part-" + randomUUID().slice(0, 8);
    await writeFile(aside, bytes);
    await rename(aside, path);
  },
};

export interface CachedNarrator extends Narrator {
  /** Sentences said from the cache, and sentences made, since this narrator was made. */
  readonly counts: () => { readonly hits: number; readonly made: number };
  /** Whether a sentence is in the cache already, without making it. */
  has(sentence: string): Promise<boolean>;
}

/** The distinct sentences, trimmed, in first-seen order: what the cache is keyed on. */
export function uniqueSentences(sentences: readonly string[]): string[] {
  return [...new Set(sentences.map((s) => s.trim()))];
}

export interface KeyState {
  /** The environment variable the voice's provider needs; null when the voice needs none. */
  readonly variable: string | null;
  /** Whether it is set now. Only a yes or no: the value is never read here. */
  readonly set: boolean;
}

/**
 * Makes (or takes from the cache) every sentence. The key is demanded only when a sentence is missing from the cache:
 * with none missing this succeeds with no key at all. With some missing and no key, nothing is called and the error names
 * how many are missing.
 */
export async function narrateAll(narrator: CachedNarrator, sentences: readonly string[], key: KeyState): Promise<{ readonly missing: number }> {
  const unique = uniqueSentences(sentences);
  const missing: string[] = [];
  for (const s of unique) if (!(await narrator.has(s))) missing.push(s);
  if (missing.length > 0 && key.variable !== null && !key.set) {
    throw new Error(
      "narration: " + missing.length + " of " + unique.length + " sentences are not in the cache for this voice, and " + key.variable +
        " is not set. Run pnpm tutorials --voice " + narrator.voice + " --narrate-only first, in a shell where it is set.",
    );
  }
  for (const s of unique) await narrator.speak(s);
  return { missing: missing.length };
}

/** A cache held in memory only: the silent narrator's, whose lengths may change with the voice's cache. */
export function memoryEdges(): CacheEdges {
  const kept = new Map<string, Uint8Array>();
  return {
    async read(path) {
      return kept.get(path) ?? null;
    },
    async write(path, bytes) {
      kept.set(path, bytes);
    },
  };
}

/** How long a voice said a sentence, from its clip in the cache (the .json beside it); null when it has not said it. */
export function cachedLength(dir: string, voice: string, edges: CacheEdges = diskEdges): (sentence: string) => Promise<number | null> {
  return async (sentence) => {
    const meta = await edges.read(join(dir, narrationKey(voice, sentence) + ".json"));
    if (meta === null) return null;
    try {
      const m = JSON.parse(new TextDecoder().decode(meta)) as { ms?: unknown };
      return typeof m.ms === "number" && m.ms > 0 ? m.ms : null;
    } catch {
      return null;
    }
  };
}

/** The inner narrator behind a folder of clips: <key>.json says the length and the file's ending. */
export function cachedNarrator(inner: Narrator, dir: string, edges: CacheEdges = diskEdges): CachedNarrator {
  let hits = 0;
  let made = 0;
  const metaPath = (key: string) => join(dir, key + ".json");
  const look = async (sentence: string): Promise<Clip | null> => {
    const key = narrationKey(inner.voice, sentence);
    const meta = await edges.read(metaPath(key));
    if (meta === null) return null;
    try {
      const m = JSON.parse(new TextDecoder().decode(meta)) as { ms?: unknown; ext?: unknown };
      if (typeof m.ms !== "number" || (m.ext !== "wav" && m.ext !== "mp3" && m.ext !== "m4a")) return null;
      const audio = await edges.read(join(dir, key + "." + m.ext));
      return audio === null ? null : { audio, ms: m.ms, ext: m.ext };
    } catch {
      return null;
    }
  };
  return {
    voice: inner.voice,
    counts: () => ({ hits, made }),
    has: async (sentence) => (await look(sentence)) !== null,
    async speak(sentence) {
      const found = await look(sentence);
      if (found !== null) {
        hits++;
        return found;
      }
      const clip = await inner.speak(sentence);
      made++;
      const key = narrationKey(inner.voice, sentence);
      await edges.write(join(dir, key + "." + clip.ext), clip.audio);
      await edges.write(metaPath(key), new TextEncoder().encode(JSON.stringify({ ms: clip.ms, ext: clip.ext, text: sentence.trim() }) + "\n"));
      return clip;
    },
    join: (clips) => inner.join(clips),
  };
}
