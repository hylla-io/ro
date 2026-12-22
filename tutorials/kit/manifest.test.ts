// From hylla-io/lara at 525f58d, tutorials/manifest.test.ts (Apache-2.0: see tutorials/kit/LICENSE). Changed for ro: node:test and a small expect (expect.ts) in place of bun:test; desk device, checked-on days and drawn pictures, ro's command.
import { describe, test } from "node:test";
import { expect } from "./expect.ts";
import { helpEntry, indexVtt, parseManifest, pictureEntries, staleLines, type TutorialManifest } from "./manifest.ts";
import { parseVtt } from "./timing.ts";

const H = "a".repeat(64);
const good = {
  v: 1, id: "first-page", number: 1, title: "Your first page", summary: "Write.", device: "desk", checkedOn: "2026-12-22", width: 1280, height: 960, hash: H, voice: "fake", durationMs: 9000,
  video: { src: "video.mp4", type: "video/mp4", bytes: 1234, withNarration: false }, poster: "poster.jpg", captions: "captions.vtt",
  chapters: [
    { title: "One", say: "One.", startMs: 500, endMs: 4000, still: "still-01.jpg", audio: "say-01.wav", audioMs: 2000 },
    { title: "Two", say: "Two.", startMs: 4000, endMs: 8000, still: "still-02.jpg", audio: "say-02.wav", audioMs: 2000 },
  ],
};

describe("the manifest", () => {
  test("reads back what the recorder writes", () => {
    const m = parseManifest(JSON.parse(JSON.stringify(good)));
    expect(m.chapters.length).toBe(2);
    expect(m.video?.withNarration).toBe(false);
  });
  test("refuses files outside its folder, overlapping chapters and a bad hash", () => {
    expect(() => parseManifest({ ...good, poster: "../poster.jpg" })).toThrow();
    expect(() => parseManifest({ ...good, video: { ...good.video, src: "/etc/x.mp4" } })).toThrow();
    expect(() => parseManifest({ ...good, chapters: [good.chapters[0], { ...good.chapters[1], startMs: 3000 }] })).toThrow();
    expect(() => parseManifest({ ...good, hash: "x" })).toThrow();
    expect(() => parseManifest({ ...good, v: 2 })).toThrow();
    expect(() => parseManifest({ ...good, video: { ...good.video, type: "video/ogg" } })).toThrow();
  });
});

describe("the staleness check", () => {
  const scripts = [{ number: 1, id: "first-page", title: "Your first page", hash: H }, { number: 5, id: "agent", title: "The agent on the page", hash: "b".repeat(64) }];
  const made = (list: TutorialManifest[]) => new Map(list.map((m) => [m.id, m]));
  test("no media at all is not a fault: they are made at build", () => {
    expect(staleLines(scripts, new Map())).toEqual([]);
  });
  test("a script changed since its media were made is named, with the command", () => {
    const m1 = parseManifest(good);
    const m5 = parseManifest({ ...good, id: "agent", number: 5, hash: "c".repeat(64) });
    expect(staleLines(scripts, made([m1, m5]))).toEqual(["tutorial 5 (The agent on the page) is out of date: run pnpm tutorials"]);
  });
  test("a script with no media, and media with no script, are named", () => {
    const m1 = parseManifest(good);
    const old = parseManifest({ ...good, id: "gone" });
    expect(staleLines(scripts, made([m1, old]))).toEqual(["tutorial 5 (The agent on the page) has no media: run pnpm tutorials", "media for gone have no script any more: run pnpm tutorials"]);
  });
});

describe("the Help page's index", () => {
  test("one metadata cue with every tutorial, paths under the media folder", () => {
    const m = parseManifest(good);
    const cues = parseVtt(indexVtt([m]));
    expect(cues.length).toBe(1);
    const value = JSON.parse(cues[0]!.text) as { v: number; tutorials: ReturnType<typeof helpEntry>[] };
    expect(value.v).toBe(1);
    expect(value.tutorials[0]!.video?.src).toBe("tutorials/media/first-page/video.mp4");
    expect(value.tutorials[0]!.chapters[1]!.audio).toBe("tutorials/media/first-page/say-02.wav");
    expect(value.tutorials[0]!.length).toBe("0:09");
  });
  test("a title holding --> cannot end the cue early", () => {
    const m = parseManifest({ ...good, title: "A --> B" });
    const cues = parseVtt(indexVtt([m]));
    expect(cues.length).toBe(1);
    expect(cues[0]!.text.includes("-->")).toBe(false);
  });
});

describe("ro's additions", () => {
  test("a tutorial's checked-on day and a chapter's drawn picture are read back", () => {
    const withPicture = { ...good, chapters: [{ ...good.chapters[0], picture: { id: "tailscale-sign-in", checkedOn: "2026-12-22" } }, good.chapters[1]] };
    const m = parseManifest(JSON.parse(JSON.stringify(withPicture)));
    expect(m.checkedOn).toBe("2026-12-22");
    expect(m.chapters[0]!.picture).toEqual({ id: "tailscale-sign-in", checkedOn: "2026-12-22" });
    expect(m.chapters[1]!.picture).toBe(undefined);
  });
  test("refuses a day that is not YYYY-MM-DD, a bad picture, and the old device names", () => {
    expect(() => parseManifest({ ...good, checkedOn: "22 December 2026" })).toThrow();
    expect(() => parseManifest({ ...good, checkedOn: undefined })).toThrow();
    expect(() => parseManifest({ ...good, chapters: [{ ...good.chapters[0], picture: { id: "../x", checkedOn: "2026-12-22" } }] })).toThrow();
    expect(() => parseManifest({ ...good, chapters: [{ ...good.chapters[0], picture: { id: "x", checkedOn: "soon" } }] })).toThrow();
    expect(() => parseManifest({ ...good, device: "ipad" })).toThrow();
  });
  test("a chapter records every drawn picture its step shows, in order; picture stays the first", () => {
    const three = [
      { id: "app-store-tailscale", checkedOn: "2026-12-22" },
      { id: "tailscale-vpn-alert", checkedOn: "2026-12-21" },
      { id: "tailscale-sign-in", checkedOn: "2026-12-22" },
    ];
    const m = parseManifest(JSON.parse(JSON.stringify({ ...good, chapters: [{ ...good.chapters[0], picture: three[0], pictures: three }, good.chapters[1]] })));
    expect(m.chapters[0]!.pictures).toEqual(three);
    expect(m.chapters[0]!.picture).toEqual(three[0]);
    expect(m.chapters[1]!.pictures).toBe(undefined);
    expect(() => parseManifest({ ...good, chapters: [{ ...good.chapters[0], pictures: "tailscale-sign-in" }] })).toThrow();
    expect(() => parseManifest({ ...good, chapters: [{ ...good.chapters[0], pictures: [{ id: "x", checkedOn: "soon" }] }] })).toThrow();
    expect(() => parseManifest({ ...good, chapters: [{ ...good.chapters[0], picture: three[1], pictures: three }] })).toThrow();
  });
  test("the recorder's entries for a step: none, one, or all of them with each one's day", () => {
    const day: Record<string, string> = { a: "2026-12-20", b: "2026-12-22" };
    const cases: [readonly string[] | undefined, object][] = [
      [undefined, {}],
      [[], {}],
      [["a"], { picture: { id: "a", checkedOn: "2026-12-20" }, pictures: [{ id: "a", checkedOn: "2026-12-20" }] }],
      [["a", "b"], { picture: { id: "a", checkedOn: "2026-12-20" }, pictures: [{ id: "a", checkedOn: "2026-12-20" }, { id: "b", checkedOn: "2026-12-22" }] }],
    ];
    for (const [ids, want] of cases) expect(pictureEntries(ids, (id) => day[id]!)).toEqual(want);
  });
});
