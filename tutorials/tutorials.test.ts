/**
 * The tutorials as a whole, as plain data: each is well formed and written short; every drawn picture exists, says it
 * is a drawing, and was checked recently enough; only made-up names appear; and the site's text (llms.txt,
 * llms-full.txt, the Markdown twins, tutorials.html, the agent block on sync.html) is exactly what the tutorials make.
 */
import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, test } from "node:test";
import { TUTORIALS } from "./all.ts";
import { daysBetween, MAX_AGE_DAYS, staleDates, systemClock, type Clock, type Dated } from "./freshness.ts";
import { sayOf } from "./kit/format.ts";
import { sentencesOf, wordsIn } from "./kit/timing.ts";
import { longDate, PICTURES } from "./pictures.ts";
import { AGENT_PROMPT, diskStills, siteFiles } from "./text.ts";
import { ROOT, STAGE, TUTORIALS_DIR } from "./world.ts";

const DOCS = join(ROOT, "docs");
const fixed = (day: string): Clock => ({ today: () => day });

describe("the tutorials", () => {
  test("set-up, its recovery code and work on the first computer first, then rooms, then what ro does that most browsers do not; ids unique; each file named by its id", () => {
    const ids = ["sync-mac-iphone", "recovery-code", "work-on-first-computer", "rooms", "strict-rooms", "sign-ins-per-room", "links-without-tracking-codes", "forget-on-quit", "https-warning", "report-a-fault", "fill-your-address"];
    assert.deepEqual(TUTORIALS.map((l) => l.tutorial.id), ids);
    assert.deepEqual(TUTORIALS.map((l) => l.number), ids.map((_, i) => i + 1));
    for (const l of TUTORIALS) assert.equal(l.file, l.tutorial.id + ".ts");
  });
  test("short sentences, one idea each: none over 22 words", () => {
    const long = TUTORIALS.flatMap((l) => l.tutorial.steps.flatMap((s) => sentencesOf(sayOf(s)).filter((x) => wordsIn(x) > 22).map((x) => l.tutorial.id + ": " + x)));
    assert.deepEqual(long, []);
  });
  test("nothing said twice", () => {
    const seen = new Set<string>();
    const twice: string[] = [];
    for (const l of TUTORIALS) for (const s of l.tutorial.steps) for (const x of sentencesOf(sayOf(s))) {
      if (seen.has(x.toLowerCase())) twice.push(x);
      seen.add(x.toLowerCase());
    }
    assert.deepEqual(twice, []);
  });
});

describe("the drawn pictures", () => {
  test("each step's picture is one of them, and each has its page, which says it is a drawing", () => {
    const ids = new Set(PICTURES.map((p) => p.id));
    for (const l of TUTORIALS) for (const s of l.tutorial.steps) for (const p of s.pictures ?? []) assert.ok(ids.has(p), l.tutorial.id + " shows " + p);
    for (const p of PICTURES) {
      const html = readFileSync(join(STAGE, "pictures", p.id + ".html"), "utf8");
      assert.match(html, /A drawing of/, p.id + " says it is a drawing");
      assert.ok(p.sources.length > 0, p.id + " names the docs it was checked against");
    }
    assert.deepEqual(readdirSync(join(STAGE, "pictures")).filter((f) => f.endsWith(".html")).map((f) => f.slice(0, -5)).sort(), [...ids].sort());
  });
  test("a date is written for a person: 22 December 2026", () => {
    const cases: [string, string][] = [["2026-12-22", "22 December 2026"], ["2027-01-05", "5 January 2027"], ["2026-03-31", "31 March 2026"]];
    for (const [day, words] of cases) assert.equal(longDate(day), words);
    assert.throws(() => longDate("22/12/2026"));
  });
});

describe("dates as things change", () => {
  const items: Dated[] = [{ what: "picture a", checkedOn: "2026-12-22" }];
  const cases: { readonly today: string; readonly stale: number; readonly why: string }[] = [
    { today: "2026-12-22", stale: 0, why: "checked today" },
    { today: "2027-03-22", stale: 0, why: "exactly 90 days later" },
    { today: "2027-03-23", stale: 1, why: "91 days later" },
    { today: "2028-01-01", stale: 1, why: "a year later" },
    { today: "2026-12-21", stale: 1, why: "a checked-on day after today is a typo" },
  ];
  for (const c of cases) {
    test("on " + c.today + ": " + c.why, () => {
      assert.equal(staleDates(items, fixed(c.today)).length, c.stale);
    });
  }
  test("the limit is 90 days and days are counted in whole days", () => {
    assert.equal(MAX_AGE_DAYS, 90);
    assert.equal(daysBetween("2026-12-22", "2027-03-22"), 90);
    assert.equal(daysBetween("2027-01-01", "2026-12-31"), -1);
  });
  test("every date in the tutorials and pictures is at most 90 days old today (else: check the live screen, then change the date)", () => {
    const all: Dated[] = [
      ...TUTORIALS.map((l) => ({ what: "tutorial " + l.tutorial.id, checkedOn: l.tutorial.checkedOn })),
      ...TUTORIALS.flatMap((l) => l.tutorial.steps.flatMap((s, i) => (s.sources ?? []).map((src) => ({ what: l.tutorial.id + " step " + (i + 1) + " source " + src.url, checkedOn: src.checkedOn })))),
      ...PICTURES.map((p) => ({ what: "picture " + p.id, checkedOn: p.checkedOn })),
    ];
    assert.deepEqual(staleDates(all, systemClock), []);
  });
});

describe("made-up names only", () => {
  test("no tailnet but example.ts.net, no address but 100.64.0.1 and 100.64.0.2", () => {
    const files = [
      ...readdirSync(TUTORIALS_DIR).filter((f) => f.endsWith(".ts")).map((f) => join(TUTORIALS_DIR, f)),
      ...readdirSync(STAGE, { recursive: true }).map(String).filter((f) => /\.(ts|html)$/.test(f)).map((f) => join(STAGE, f)),
    ];
    const bad: string[] = [];
    for (const f of files) {
      const text = readFileSync(f, "utf8");
      for (const m of text.matchAll(/[a-z0-9-]+\.ts\.net/gi)) if (!/^(my-mac|my-iphone|my-laptop|my-studio|mac)?\.?example\.ts\.net$/i.test(m[0]) && m[0].toLowerCase() !== "example.ts.net") bad.push(f + ": " + m[0]);
      for (const m of text.matchAll(/\b100\.\d+\.\d+\.\d+\b/g)) if (m[0] !== "100.64.0.1" && m[0] !== "100.64.0.2") bad.push(f + ": " + m[0]);
    }
    assert.deepEqual(bad, []);
  });
});

describe("the site's text is the tutorials' (else: pnpm tutorials --text)", () => {
  const sync = readFileSync(join(DOCS, "sync.html"), "utf8");
  for (const [name, text] of siteFiles(TUTORIALS, sync, diskStills(DOCS))) {
    test("docs/" + name, () => {
      assert.ok(existsSync(join(DOCS, name)), "docs/" + name + " is missing");
      assert.equal(readFileSync(join(DOCS, name), "utf8"), text);
    });
  }
  test("the agent prompt points at llms.txt, goes one step at a time, and asks for no secret", () => {
    assert.match(AGENT_PROMPT, /https:\/\/ro\.hylla\.io\/llms\.txt/);
    assert.match(AGENT_PROMPT, /one step at a time/);
    assert.match(AGENT_PROMPT, /wait until I say it is done/);
    assert.match(AGENT_PROMPT, /Never ask me for a password, a pairing code, a pairing link or a recovery code/);
  });
  test("every still the page shows is on the site and under 150 KB", () => {
    const html = readFileSync(join(DOCS, "tutorials.html"), "utf8");
    for (const m of html.matchAll(/<img src="([^"]+)"/g)) {
      const bytes = readFileSync(join(DOCS, m[1]!)).length;
      assert.ok(bytes < 150_000, m[1] + " is " + bytes + " bytes");
    }
  });
});
