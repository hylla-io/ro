import { describe, expect, test } from "vitest";
import {
  buildReport,
  composeBody,
  deriveTitle,
  deviceText,
  issueUrl,
  NEW_ISSUE,
  SHORTENED,
  URL_LIMIT,
  type ReportDraft,
} from "../lib/report";

const DEVICE = deviceText({ version: "1.2.3", system: "macOS 26.1.0", model: "Mac15,3" });
const CRASH = "Last crash, 2026-12-01 10:00:00 UTC:\nro 1.2.3 stopped at a.rs:1:2: bad <url>";

const fault = (over: Partial<ReportDraft> = {}): ReportDraft => ({
  kind: "fault",
  title: "The tab went blank",
  answers: ["The tab went blank\nafter a reload", "The page", "Reload twice"],
  ...over,
});

/** The address split into its parts, decoded as GitHub reads them. */
function parts(url: string) {
  const [base, query] = url.split("?") as [string, string];
  const params = query.split("&").map((pair) => {
    const [key, value] = pair.split("=") as [string, string];
    return [key, decodeURIComponent(value)] as const;
  });
  return { base, params: Object.fromEntries(params), keys: params.map(([key]) => key) };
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

describe("what is sent", () => {
  test("the address holds only the title, the person's words and the label", () => {
    const report = buildReport(fault({ device: DEVICE, crash: CRASH }));
    const { base, params, keys } = parts(report.url);
    expect(base).toBe(NEW_ISSUE);
    expect(base).toBe("https://github.com/hylla-io/ro/issues/new");
    expect(keys).toEqual(["title", "body", "labels"]);
    expect(params.title).toBe("The tab went blank");
    expect(params.labels).toBe("fault");
    expect(params.body).toBe(report.body);
    // The body is the headings, the answers and what was ticked: nothing else.
    expect(report.body).toBe(
      [
        "### What happened?\n\nThe tab went blank\nafter a reload",
        "### What did you expect?\n\nThe page",
        "### How can we make it happen again?\n\nReload twice",
        "### Device\n\n```\nro version: 1.2.3\nSystem: macOS 26.1.0\nModel: Mac15,3\n```",
        `### Crash note\n\n\`\`\`\n${CRASH}\n\`\`\``,
      ].join("\n\n"),
    );
    expect(report.shortened).toBe(false);
    expect(report.tooLong).toBe(false);
  });

  test("with both boxes off the body holds no device info and no crash note", () => {
    const report = buildReport(fault({ device: null, crash: null }));
    const { params } = parts(report.url);
    for (const fact of [
      "1.2.3",
      "macOS",
      "Mac15,3",
      "ro version",
      "System:",
      "Model:",
      "Device",
      "crash",
    ])
      expect(params.body).not.toContain(fact);
    expect(params.body).toBe(composeBody(fault()));
  });

  test("only the ticked evidence goes in", () => {
    const device = parts(buildReport(fault({ device: DEVICE })).url).params.body!;
    expect(device).toContain("Mac15,3");
    expect(device).not.toContain("Last crash");
    const crash = parts(buildReport(fault({ crash: CRASH })).url).params.body!;
    expect(crash).toContain("Last crash");
    expect(crash).not.toContain("Mac15,3");
  });

  test("a suggestion asks its own questions and leaves out what was not answered", () => {
    const report = buildReport({
      kind: "feature",
      title: "Tabs by colour",
      answers: ["Colour my tabs", "", "a third answer a fault would ask for"],
    });
    expect(report.body).toBe("### What do you want to do?\n\nColour my tabs");
    expect(parts(report.url).params.labels).toBe("feature");
  });

  test("every character survives the address: the decoded text is the text", () => {
    const tricky = "50% & more?\n#1 + =x \"quoted\" 'single' <b>ü 中文 🙂</b>/a?b=c&d";
    const report = buildReport(fault({ title: tricky, answers: [tricky, "", ""] }));
    const { params } = parts(report.url);
    expect(params.title).toBe(tricky);
    expect(params.body).toBe(`### What happened?\n\n${tricky}`);
    expect(report.url).not.toMatch(/\s/u);
  });

  test("text with backticks cannot close the block it is shown in", () => {
    const body = composeBody(fault({ crash: "a ``` b ````` c" }));
    expect(body).toContain("``````\na ``` b ````` c\n``````");
  });

  test("the address stays under the limit by cutting the crash note first", () => {
    const crash = Array.from(
      { length: 400 },
      (_, n) => `frame ${n} at somewhere::deep::inside`,
    ).join("\n");
    const report = buildReport(fault({ device: DEVICE, crash }));
    expect(report.url.length).toBeLessThanOrEqual(URL_LIMIT);
    expect(report.shortened).toBe(true);
    expect(report.tooLong).toBe(false);
    const { params } = parts(report.url);
    expect(params.body).toContain(SHORTENED);
    expect(params.body).toContain("frame 0 at");
    // The person's words and the device info are whole.
    expect(params.body).toContain("Reload twice");
    expect(params.body).toContain("Model: Mac15,3");
    // As much of the note as fits: one more character would not.
    expect(report.url.length).toBeGreaterThan(URL_LIMIT - 200);
  });

  test("the person's own words are never cut: too long opens nothing", () => {
    const words = "word ".repeat(2000);
    const report = buildReport(fault({ answers: [words, "", ""], crash: CRASH }));
    expect(report.tooLong).toBe(true);
    expect(report.body).toContain(words.trim());
    expect(report.body).not.toContain("Last crash");
    expect(buildReport(fault({ answers: [words, "", ""] })).tooLong).toBe(true);
  });

  test("the address is built from the label, the title and the body alone", () => {
    expect(issueUrl("feature", "a b", "c&d")).toBe(
      `${NEW_ISSUE}?title=a%20b&body=c%26d&labels=feature`,
    );
  });
});
