// From hylla-io/lara at 525f58d, tutorials/narration.test.ts (Apache-2.0: see tutorials/kit/LICENSE). Changed for ro: node:test and a small expect (expect.ts) in place of bun:test.
import { describe, test } from "node:test";
import { expect } from "./expect.ts";
import { cachedLength, cachedNarrator, narrateAll, type CacheEdges, type Clip, fakeNarrator, joinWavs, memoryEdges, narrationKey, type Narrator, placeWavs, readWav, silenceWav, wavBytes, wavMs } from "./narration.ts";
import { estimateMs } from "./timing.ts";

describe("the fake narrator", () => {
  test("says nothing for as long as the sentence would take", async () => {
    const s = "Open the menu and tap Paper.";
    const clip = await fakeNarrator().speak(s);
    expect(clip.ext).toBe("wav");
    expect(Math.abs(clip.ms - estimateMs(s))).toBeLessThanOrEqual(1);
    const w = readWav(clip.audio);
    expect(w.rate).toBe(8000);
    expect(w.data.every((b) => b === 0x80)).toBe(true);
  });
  test("paced as a voice said it: a sentence the voice's cache holds is as long as its clip; another is estimated", async () => {
    const edges = memoryEdges();
    const voice = "openrouter:hexgrad/kokoro-82m:af_heart";
    await edges.write("/c/" + narrationKey(voice, "Tap Next.") + ".json", new TextEncoder().encode(JSON.stringify({ ms: 1234, ext: "mp3", text: "Tap Next." })));
    await edges.write("/c/" + narrationKey(voice, "Broken.") + ".json", new TextEncoder().encode("{not json"));
    const fake = fakeNarrator(undefined, cachedLength("/c", voice, edges));
    expect((await fake.speak("Tap Next.")).ms).toBe(1234);
    expect((await fake.speak("Broken.")).ms).toBe(estimateMs("Broken."));
    expect((await fake.speak("Never said.")).ms).toBe(estimateMs("Never said."));
    // Another voice's clip is not this one's.
    expect(await cachedLength("/c", "mac:Samantha", edges)("Tap Next.")).toBeNull();
  });
  test("joins a step's sentences and says where each one is", async () => {
    const n = fakeNarrator();
    const j = await n.join([await n.speak("One two three four five six."), await n.speak("Seven.")]);
    expect(j.partMs.length).toBe(2);
    expect(Math.abs(j.ms - (j.partMs[0]! + j.partMs[1]!))).toBeLessThanOrEqual(1);
  });
  test("places each sentence where its beat started, quiet between, never two at once", () => {
    const tone = (ms: number) => wavBytes(new Uint8Array(ms * 8).fill(0x90));
    const p = placeWavs([{ audio: tone(500), atMs: 0 }, { audio: tone(250), atMs: 2000 }, { audio: tone(100), atMs: 2100 }]);
    expect(p.partMs).toEqual([500, 250, 100]);
    const d = readWav(p.audio).data;
    // The first sentence, then quiet until 2 s, then the second; the third would start inside it, so it follows it.
    expect([d[0], d[500 * 8], d[1999 * 8], d[2000 * 8], d[2249 * 8], d[2250 * 8], d[2349 * 8]]).toEqual([0x90, 0x80, 0x80, 0x90, 0x90, 0x90, 0x90]);
    expect(p.ms).toBe(2350);
    expect(() => placeWavs([{ audio: silenceWav(100, 8000), atMs: 0 }, { audio: silenceWav(100, 16000), atMs: 500 }])).toThrow();
  });
  test("WAV parts in different formats are not joined", () => {
    expect(() => joinWavs([silenceWav(100, 8000), silenceWav(100, 16000)])).toThrow();
    expect(wavMs(silenceWav(1500))).toBe(1500);
  });
});

/** A disk in memory. */
function memory(): CacheEdges & { files: Map<string, Uint8Array> } {
  const files = new Map<string, Uint8Array>();
  return { files, read: async (p) => files.get(p) ?? null, write: async (p, b) => void files.set(p, b) };
}

/** A narrator that counts its calls: the paid voice's place in a test. */
function counting(): Narrator & { calls: string[] } {
  const calls: string[] = [];
  const inner = fakeNarrator();
  return { voice: "openrouter:hexgrad/kokoro-82m:af_heart", calls, speak: async (s): Promise<Clip> => (calls.push(s), inner.speak(s)), join: inner.join };
}

describe("the cache", () => {
  test("is keyed on the voice and the sentence's text", () => {
    const k = narrationKey("v", "Tap Paper.");
    expect(k).toMatch(/^[0-9a-f]{64}$/);
    expect(narrationKey("v", "  Tap Paper. ")).toBe(k);
    expect(narrationKey("v", "Tap paper.")).not.toBe(k);
    expect(narrationKey("w", "Tap Paper.")).not.toBe(k);
  });
  test("an unchanged sentence is never made twice; a changed one is", async () => {
    const disk = memory();
    const paid = counting();
    const a = cachedNarrator(paid, "/c", disk);
    await a.speak("Tap Paper.");
    await a.speak("Pick a colour.");
    // Another run, the same folder: only the new sentence is made.
    const b = cachedNarrator(paid, "/c", disk);
    expect(await b.has("Tap Paper.")).toBe(true);
    await b.speak("Tap Paper.");
    await b.speak("Pick a colour and a ruling.");
    expect(paid.calls).toEqual(["Tap Paper.", "Pick a colour.", "Pick a colour and a ruling."]);
    expect(b.counts()).toEqual({ hits: 1, made: 1 });
  });
  test("a damaged entry is made again, not trusted", async () => {
    const disk = memory();
    const paid = counting();
    const n = cachedNarrator(paid, "/c", disk);
    await n.speak("One.");
    for (const k of disk.files.keys()) if (k.endsWith(".json")) disk.files.set(k, new TextEncoder().encode("{"));
    await cachedNarrator(paid, "/c", disk).speak("One.");
    expect(paid.calls).toEqual(["One.", "One."]);
  });
});

describe("narrateAll", () => {
  const sentences = ["Tap Paper.", "Pick a colour.", "Tap Paper. "];
  test("makes each distinct sentence once, with the key set", async () => {
    const paid = counting();
    const n = cachedNarrator(paid, "/c", memory());
    expect(await narrateAll(n, sentences, { variable: "SOME_KEY", set: true })).toEqual({ missing: 2 });
    expect(paid.calls).toEqual(["Tap Paper.", "Pick a colour."]);
    expect(n.counts()).toEqual({ hits: 0, made: 2 });
  });
  test("with every sentence cached it needs no key and calls nothing", async () => {
    const disk = memory();
    await narrateAll(cachedNarrator(counting(), "/c", disk), sentences, { variable: "SOME_KEY", set: true });
    const paid = counting();
    const n = cachedNarrator(paid, "/c", disk);
    expect(await narrateAll(n, sentences, { variable: "SOME_KEY", set: false })).toEqual({ missing: 0 });
    expect(paid.calls).toEqual([]);
    expect(n.counts()).toEqual({ hits: 2, made: 0 });
  });
  test("a sentence missing and no key: fails naming how many, calls nothing, points to --narrate-only", async () => {
    const disk = memory();
    await cachedNarrator(counting(), "/c", disk).speak("Tap Paper.");
    const paid = counting();
    const n = cachedNarrator(paid, "/c", disk);
    let message = "";
    try {
      await narrateAll(n, sentences, { variable: "SOME_KEY", set: false });
    } catch (e) {
      message = (e as Error).message;
    }
    expect(message).toContain("1 of 2 sentences are not in the cache");
    expect(message).toContain("SOME_KEY is not set");
    expect(message).toContain("--narrate-only first");
    expect(paid.calls).toEqual([]);
  });
  test("a voice that needs no key is never refused", async () => {
    const n = cachedNarrator(counting(), "/c", memory());
    expect(await narrateAll(n, sentences, { variable: null, set: true })).toEqual({ missing: 2 });
  });
});
