import { readFileSync } from "node:fs";
import { describe, expect, test } from "vitest";
import {
  buildReport,
  composeBody,
  deriveTitle,
  FORMS,
  formFields,
  issueUrl,
  NEW_ISSUE,
  SHORTENED,
  URL_LIMIT,
  type DeviceFacts,
  type ReportDraft,
  type ReportKind,
} from "../lib/report";
import { fitSide, PICTURE_SIDE } from "../lib/picture";

const DEVICE: DeviceFacts = { version: "1.2.3", system: "macOS 26.1.0", model: "Mac15,3" };
const CRASH = "Last crash, 2026-12-01 10:00:00 UTC:\nro 1.2.3 stopped at a.rs:1:2: bad <url>";

const fault = (over: Partial<ReportDraft> = {}): ReportDraft => ({
  kind: "fault",
  title: "The tab went blank",
  answers: ["The tab went blank\nafter a reload", "The page", "Reload twice"],
  ...over,
});

/** The address's parts, decoded as GitHub reads them, in order. */
function parts(url: string) {
  const [base, query] = url.split("?") as [string, string];
  const pairs = query.split("&").map((pair) => {
    const [key, value] = pair.split("=") as [string, string];
    return [decodeURIComponent(key), decodeURIComponent(value)] as const;
  });
  return { base, params: Object.fromEntries(pairs), keys: pairs.map(([key]) => key) };
}

/** The issue form as the repository declares it. */
function form(kind: ReportKind) {
  const text = readFileSync(
    new URL(`../../../../../.github/ISSUE_TEMPLATE/${FORMS[kind].template}`, import.meta.url),
    "utf8",
  );
  const ids = [...text.matchAll(/^\s+id:\s*(\S+)\s*$/gmu)].map((match) => match[1]!);
  const labels = /^labels:\s*\[(.*)\]\s*$/mu.exec(text)?.[1] ?? "";
  // The type of each field, by id.
  const types = Object.fromEntries(
    [...text.matchAll(/- type:\s*(\S+)\s*\n\s+id:\s*(\S+)/gu)].map((m) => [m[2]!, m[1]!]),
  );
  return { ids, labels, types };
}

describe("the title", () => {
  test("is the first written line of the first answer, on one line", () => {
    expect(deriveTitle("\n  The tab   went blank \nafter a reload")).toBe("The tab went blank");
    expect(deriveTitle("")).toBe("");
    expect(deriveTitle(" \n\t\n")).toBe("");
  });

  test("is cut to a short line, by whole characters", () => {
    const long = "é".repeat(200);
    const title = deriveTitle(long);
    expect(Array.from(title)).toHaveLength(80);
    expect(title.endsWith("…")).toBe(true);
    expect(deriveTitle("🙂".repeat(100)).endsWith("🙂…")).toBe(true);
  });
});

describe("the form each kind fills", () => {
  // (kind, label the form gives)
  const cases: [ReportKind, string][] = [
    ["fault", "bug"],
    ["feature", "enhancement"],
  ];
  test.each(cases)("a %s names a form that gives the label %s", (kind, label) => {
    expect(FORMS[kind].label).toBe(label);
    expect(form(kind).labels).toContain(`"${label}"`);
  });

  test.each(cases)("every field a %s fills is a text field of its form", (kind) => {
    const { ids, types } = form(kind);
    const draft: ReportDraft = {
      kind,
      title: "t",
      answers: ["a", "b", "c"],
      device: DEVICE,
      crash: CRASH,
    };
    const filled = formFields(draft).map(([id]) => id);
    expect(filled.length).toBeGreaterThan(0);
    for (const id of filled) {
      expect(ids, id).toContain(id);
      // GitHub fills only inputs and text areas from an address.
      expect(["input", "textarea"], id).toContain(types[id]);
    }
  });
});

describe("what is sent", () => {
  test("a sample fault opens the fault form with each answer in its field", () => {
    const report = buildReport(fault({ device: DEVICE, crash: CRASH }));
    expect(report.url).toBe(
      NEW_ISSUE +
        "?template=bug_report.yml" +
        "&title=The%20tab%20went%20blank" +
        "&what-happened=The%20tab%20went%20blank%0Aafter%20a%20reload" +
        "&expected=The%20page" +
        "&steps=Reload%20twice" +
        "&version=1.2.3" +
        "&os-version=macOS%2026.1.0" +
        "&logs=Model%3A%20Mac15%2C3%0A%0ALast%20crash%2C%202026-12-01%2010%3A00%3A00%20UTC%3A%0Aro%201.2.3%20stopped%20at%20a.rs%3A1%3A2%3A%20bad%20%3Curl%3E",
    );
    expect(NEW_ISSUE).toBe("https://github.com/hylla-io/ro/issues/new");
    // No label by address: only people who may label issues could set one.
    // No body: a form ignores it.
    expect(parts(report.url).keys).not.toContain("labels");
    expect(parts(report.url).keys).not.toContain("body");
    expect(report.shortened).toBe(false);
    expect(report.copyWords).toBeNull();
    // The preview shows the same words under their headings.
    expect(report.body).toBe(
      [
        "### What happened?\n\nThe tab went blank\nafter a reload",
        "### What did you expect?\n\nThe page",
        "### How can we make it happen again?\n\nReload twice",
        "### Device\n\n```\nro version: 1.2.3\nSystem: macOS 26.1.0\nModel: Mac15,3\n```",
        `### Crash note\n\n\`\`\`\n${CRASH}\n\`\`\``,
      ].join("\n\n"),
    );
  });

  test("a sample feature request opens the feature form, its answers in its fields", () => {
    const report = buildReport({
      kind: "feature",
      title: "Tabs by colour",
      answers: ["Colour my tabs", "I have many", "a third answer a fault would ask for"],
      device: DEVICE,
      crash: CRASH,
    });
    expect(report.url).toBe(
      NEW_ISSUE +
        "?template=feature_request.yml&title=Tabs%20by%20colour" +
        "&proposal=Colour%20my%20tabs&problem=I%20have%20many",
    );
    // A feature form has no place for device facts or a crash note.
    expect(report.body).toBe(
      "### What do you want to do?\n\nColour my tabs\n\n### Why?\n\nI have many",
    );
  });

  test("with both boxes off nothing of the device goes in", () => {
    const report = buildReport(fault({ device: null, crash: null }));
    const { keys, params } = parts(report.url);
    expect(keys).toEqual(["template", "title", "what-happened", "expected", "steps"]);
    for (const fact of ["1.2.3", "macOS", "Mac15,3", "Model", "crash"])
      expect(Object.values(params).join("\n")).not.toContain(fact);
    expect(report.body).toBe(composeBody(fault()));
  });

  test("only the ticked evidence goes in", () => {
    const device = parts(buildReport(fault({ device: DEVICE })).url).params;
    expect(device.version).toBe("1.2.3");
    expect(device.logs).toBe("Model: Mac15,3");
    const crash = parts(buildReport(fault({ crash: CRASH })).url).params;
    expect(crash.version).toBeUndefined();
    expect(crash.logs).toBe(CRASH);
  });

  test("an unanswered question leaves its field out", () => {
    const { keys } = parts(buildReport(fault({ answers: ["Only this", "", "  "] })).url);
    expect(keys).toEqual(["template", "title", "what-happened"]);
  });

  test("every character survives the address: the decoded text is the text", () => {
    const tricky = "50% & more?\n#1 + =x \"quoted\" 'single' <b>ü 中文 🙂</b>/a?b=c&d";
    const report = buildReport(fault({ title: tricky, answers: [tricky, "", ""] }));
    const { params } = parts(report.url);
    expect(params.title).toBe(tricky);
    expect(params["what-happened"]).toBe(tricky);
    expect(report.url).not.toMatch(/\s/u);
    // The same address the platform's own parser reads.
    expect(new URL(report.url).searchParams.get("what-happened")).toBe(tricky);
  });

  test("text with backticks cannot close the block it is shown in", () => {
    const body = composeBody(fault({ crash: "a ``` b ````` c" }));
    expect(body).toContain("``````\na ``` b ````` c\n``````");
  });

  test("the address is the form, the title and the fields, in that order", () => {
    expect(issueUrl("feature", "a b", [["problem", "c&d"]])).toBe(
      `${NEW_ISSUE}?template=feature_request.yml&title=a%20b&problem=c%26d`,
    );
  });
});

describe("when the words are longer than a link carries", () => {
  test("the crash note is cut first, and says so", () => {
    const crash = Array.from(
      { length: 400 },
      (_, n) => `frame ${n} at somewhere::deep::inside`,
    ).join("\n");
    const report = buildReport(fault({ device: DEVICE, crash }));
    expect(report.url.length).toBeLessThanOrEqual(URL_LIMIT);
    expect(report.shortened).toBe(true);
    expect(report.copyWords).toBeNull();
    const { params } = parts(report.url);
    expect(params.logs).toContain(SHORTENED);
    expect(params.logs).toContain("frame 0 at");
    // The person's words and the device info are whole.
    expect(params.steps).toBe("Reload twice");
    expect(params.version).toBe("1.2.3");
    // As much of the note as fits.
    expect(report.url.length).toBeGreaterThan(URL_LIMIT - 200);
  });

  test("the person's words are never cut: they go whole by the clipboard", () => {
    const words = "word ".repeat(2000);
    const report = buildReport(fault({ answers: [words, "", ""], device: DEVICE, crash: CRASH }));
    expect(report.copyWords).not.toBeNull();
    // What is copied is everything, the crash note whole.
    expect(report.copyWords).toBe(report.body);
    expect(report.copyWords).toContain(words.trim());
    expect(report.copyWords).toContain(CRASH);
    expect(report.shortened).toBe(false);
    // The address still opens the right form, with the title and the
    // short device facts, and fits.
    expect(report.url.length).toBeLessThanOrEqual(URL_LIMIT);
    const { keys, params } = parts(report.url);
    expect(keys).toEqual(["template", "title", "version", "os-version"]);
    expect(params.template).toBe("bug_report.yml");
    expect(params.title).toBe("The tab went blank");
  });

  test("the limit is where it starts: one character over goes by the clipboard", () => {
    const fits = buildReport(fault());
    expect(buildReport(fault(), fits.url.length).copyWords).toBeNull();
    expect(buildReport(fault(), fits.url.length - 1).copyWords).toBe(fits.body);
  });
});

describe("a picture's size", () => {
  // (name, width, height, expected)
  const cases: [string, number, number, { width: number; height: number }][] = [
    ["an iPhone screenshot stays whole", 1320, 2868, { width: 1320, height: 2868 }],
    ["a 5K screenshot stays whole", 5120, 2880, { width: 5120, height: 2880 }],
    ["a larger photo is scaled to the side", 8064, 6048, { width: 5120, height: 3840 }],
    ["a tall one keeps its shape", 1000, 10240, { width: 500, height: 5120 }],
    ["never zero", 0, 0, { width: 1, height: 1 }],
    ["never below one when scaled", 100000, 1, { width: 5120, height: 1 }],
  ];
  test.each(cases)("%s", (_name, width, height, expected) => {
    expect(fitSide(width, height)).toEqual(expected);
  });

  test("a smaller side scales down further", () => {
    expect(fitSide(2000, 1000, 1000)).toEqual({ width: 1000, height: 500 });
    expect(PICTURE_SIDE).toBe(5120);
  });
});
