// From hylla-io/lara at 525f58d, tutorials/timing.test.ts (Apache-2.0: see tutorials/kit/LICENSE). Changed for ro: node:test and a small expect (expect.ts) in place of bun:test.
import { describe, test } from "node:test";
import { expect } from "./expect.ts";
import { BEAT_GAP_MS, type BeatClock, beatStartsFromMarks, captionCues, syncColourOf, chapterTitle, clock, contentHash, END_TAIL_MS, estimateMs, LEAD_MS, MIN_SENTENCE_MS, paceBeat, parseVtt, quietStretches, runBeat, sentencesOf, SETTLE_MS, STEP_GAP_MS, toVtt, videoEndMs, vttTime, wordsIn } from "./timing.ts";

describe("the video's end and its quiet stretches", () => {
  const beats = [
    { startMs: 0, audioMs: 2000, cueEndMs: 2000 },
    // An action that runs on 3 s past its sentence: a quiet stretch a person waits through.
    { startMs: 2250, audioMs: 1000, cueEndMs: 6250 },
    { startMs: 6700, audioMs: 1500, cueEndMs: 8200 },
  ];
  test("the video ends a little after the last word, or after the last action when that is later", () => {
    expect(END_TAIL_MS).toBe(1200);
    expect(videoEndMs(beats)).toBe(8200 + 1200);
    expect(videoEndMs([...beats.slice(0, 2), { startMs: 6700, audioMs: 1500, cueEndMs: 9000 }])).toBe(9000 + 1200);
    expect(videoEndMs([])).toBe(END_TAIL_MS);
  });
  test("a quiet stretch is the time from one sentence's end to the next sentence's start, or to the end", () => {
    expect(quietStretches(beats, videoEndMs(beats))).toEqual([{ fromMs: 3250, ms: 3450, after: 1 }]);
    expect(quietStretches(beats, videoEndMs(beats), 5000)).toEqual([]);
    // The tail after the last word counts too.
    expect(quietStretches(beats, 8200 + 4000)).toEqual([{ fromMs: 3250, ms: 3450, after: 1 }, { fromMs: 8200, ms: 4000, after: 2 }]);
  });
});

describe("pacing", () => {
  test("a narration is estimated at 165 words a minute", () => {
    expect(wordsIn("Tap Convert to LaTeX.")).toBe(4);
    expect(wordsIn("x² — 2x is one word")).toBe(5);
    // 33 words: 12 seconds at 165 a minute.
    expect(estimateMs(Array.from({ length: 33 }, () => "word").join(" "))).toBe(12_000);
    expect(estimateMs("Right.")).toBe(MIN_SENTENCE_MS);
    expect(() => estimateMs("a", 0)).toThrow();
  });
});

/** A clock that only moves when slept on, or when an action says it took time: no real time passes. */
function fakeClock(): BeatClock & { slept: number[]; advance(ms: number): void } {
  let t = 0;
  const slept: number[] = [];
  return {
    slept,
    now: () => t,
    sleep: async (ms) => {
      slept.push(ms);
      t += ms;
    },
    advance: (ms) => void (t += ms),
  };
}

describe("beats: each action at its own sentence", () => {
  test("an action quicker than its sentence: it starts just after the sentence starts, and the sentence is heard out", () => {
    expect(paceBeat({ audioMs: 2000, actionMs: 600 })).toEqual({ actionAtMs: LEAD_MS, cueEndMs: 2000, endMs: 2000 + BEAT_GAP_MS });
  });
  test("an action slower than its sentence holds the caption until it has settled, and the next sentence waits for it", () => {
    expect(paceBeat({ audioMs: 1000, actionMs: 3000 })).toEqual({ actionAtMs: LEAD_MS, cueEndMs: LEAD_MS + 3000, endMs: LEAD_MS + 3000 + SETTLE_MS });
  });
  test("a sentence with no action starts nothing, and a hold comes on top", () => {
    expect(paceBeat({ audioMs: 1500, actionMs: null, holdMs: 400, gapMs: 600 })).toEqual({ actionAtMs: 0, cueEndMs: 1500, endMs: 2500 });
  });
  test("a step of three beats: the second sentence starts only once the first action is done", async () => {
    const clock = fakeClock();
    const seen: string[] = [];
    const act = (name: string, ms: number) => async () => {
      seen.push(name + "@" + clock.now());
      clock.advance(ms);
    };
    const a = await runBeat({ paced: true, clock, audioMs: 1000, act: act("tap", 2500) });
    const b = await runBeat({ paced: true, clock, audioMs: 1800 });
    const c = await runBeat({ paced: true, clock, audioMs: 900, act: act("write", 200), gapMs: STEP_GAP_MS });
    // The tap starts 0.3 s into its sentence; it outlasts the sentence, so the caption is held and the next waits.
    expect(seen[0]).toBe("tap@" + LEAD_MS);
    expect(a).toEqual({ startMs: 0, cueEndMs: LEAD_MS + 2500, endMs: LEAD_MS + 2500 + SETTLE_MS });
    expect(b).toEqual({ startMs: a.endMs, cueEndMs: a.endMs + 1800, endMs: a.endMs + 1800 + BEAT_GAP_MS });
    expect(seen[1]).toBe("write@" + (b.endMs + LEAD_MS));
    expect(c).toEqual({ startMs: b.endMs, cueEndMs: b.endMs + 900, endMs: b.endMs + 900 + STEP_GAP_MS });
    const cues = captionCues([{ say: "Tap it.", ...a }, { say: "It opens.", ...b }, { say: "Write.", ...c }]);
    expect(cues.map((q) => [q.startMs, q.endMs])).toEqual([[a.startMs, a.cueEndMs], [b.startMs, b.cueEndMs], [c.startMs, c.cueEndMs]]);
  });
  test("not paced (the browser suite): the action runs at once and nothing waits for time", async () => {
    const clock = fakeClock();
    let ran = 0;
    let after = 0;
    const r = await runBeat({ paced: false, clock, audioMs: 5000, holdMs: 900, act: async () => void ran++, afterAct: async () => void after++ });
    expect([ran, after, clock.slept]).toEqual([1, 1, []]);
    expect(r).toEqual({ startMs: 0, endMs: 0, cueEndMs: 0 });
  });
  test("the still is taken when the action has settled, before the wait", async () => {
    const clock = fakeClock();
    const at: number[] = [];
    await runBeat({ paced: true, clock, audioMs: 3000, act: async () => clock.advance(500), afterAct: async () => void at.push(clock.now()) });
    expect(at).toEqual([LEAD_MS + 500]);
    expect(clock.now()).toBe(3000 + BEAT_GAP_MS);
  });
});

describe("the sync mark: each beat's start, found in the video", () => {
  test("its two colours, as a video encoder leaves them, and anything else is neither", () => {
    expect([syncColourOf(226, 24, 31), syncColourOf(18, 25, 228), syncColourOf(250, 250, 245), syncColourOf(120, 60, 120)]).toEqual([0, 1, null, null]);
  });
  test("a beat starts where the mark first takes its colour; the same colour again, after a new page, is not a beat", () => {
    const frames = [
      { t: 0, colour: null }, { t: 0.04, colour: null }, { t: 0.4, colour: 0 }, { t: 1.2, colour: 0 },
      // A new page mid-beat: the mark is gone, then back in the same colour.
      { t: 1.6, colour: null }, { t: 2.9, colour: 0 },
      { t: 3.3, colour: 1 }, { t: 3.34, colour: null }, { t: 5.0, colour: 0 }, { t: 6.0, colour: 1 },
    ] as const;
    expect(beatStartsFromMarks(frames, 3)).toEqual([0.4, 3.3, 5.0]);
    expect(beatStartsFromMarks(frames, 4)).toEqual([0.4, 3.3, 5.0, 6.0]);
    expect(beatStartsFromMarks(frames, 5)).toBe(null);
  });
});

describe("captions", () => {
  test("sentences are cut at their end marks", () => {
    expect(sentencesOf("Tap it. Then draw!  Is it there? yes")).toEqual(["Tap it.", "Then draw!", "Is it there?", "yes"]);
    expect(sentencesOf("  ")).toEqual([]);
  });
  test("one caption a beat, held to its caption's end but never past the next beat's start", () => {
    const cues = captionCues([
      { say: "One.", startMs: 1000, cueEndMs: 2200 },
      { say: "Two.", startMs: 2000, cueEndMs: 3100 },
      { say: "Three. ", startMs: 5000, cueEndMs: 5000 },
    ]);
    expect(cues).toEqual([
      { startMs: 1000, endMs: 2000, text: "One." },
      { startMs: 2000, endMs: 3100, text: "Two." },
      { startMs: 5000, endMs: 5001, text: "Three." },
    ]);
  });
  test("WebVTT times and files, written and read back", () => {
    expect(vttTime(3_723_004)).toBe("01:02:03.004");
    expect(vttTime(-5)).toBe("00:00:00.000");
    const cues = [{ startMs: 1500, endMs: 2500, text: "B -->" }, { startMs: 0, endMs: 1000, text: "A." }];
    const text = toVtt(cues);
    expect(text.startsWith("WEBVTT\n\n1\n00:00:00.000 --> 00:00:01.000\nA.")).toBe(true);
    expect(parseVtt(text)).toEqual([{ startMs: 0, endMs: 1000, text: "A." }, { startMs: 1500, endMs: 2500, text: "B →" }]);
  });
  test("a chapter is named by its first sentence, cut at a word", () => {
    expect(chapterTitle("Tap Paper. Then pick.")).toBe("Tap Paper");
    const long = chapterTitle("This is a very long first sentence that goes on and on well past sixty characters in all.");
    expect(long.endsWith("…") && long.length <= 61).toBe(true);
  });
});

describe("the content hash", () => {
  test("follows the script and its narration, and nothing else", () => {
    const a = contentHash("say: 'Hi.'", ["Hi."]);
    expect(a).toMatch(/^[0-9a-f]{64}$/);
    expect(contentHash("say: 'Hi.'", ["Hi."])).toBe(a);
    expect(contentHash("say: 'Hi.'\r\n", ["Hi."])).toBe(contentHash("say: 'Hi.'\n", ["Hi."]));
    expect(contentHash("say: 'Hello.'", ["Hi."])).not.toBe(a);
    expect(contentHash("say: 'Hi.'", ["Hello."])).not.toBe(a);
  });
  test("a clock for a person", () => {
    expect(clock(65_400)).toBe("1:05");
    expect(clock(0)).toBe("0:00");
  });
});
