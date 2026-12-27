import "$styles/global.css";
import { beforeEach, expect, test, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { agentRuns } from "$domain/agent-runs";
import { aRun, ended, found, reason } from "$shared/lib/tests/agent-runs";
import { applyLanguage } from "$shared/lib/locale.svelte";
import type {
  AgentRun,
  RunAsked,
  RunChanged,
  RunReason,
  RunResult,
  RunTarget,
} from "$shared/ipc/bindings";
import { stage, target } from "./remote-stage";
import "../components/WorkCanvas.svelte";
import "../components/remote/RunsSheet.svelte";

const native = vi.hoisted(() => ({
  call: vi.fn(),
  target: vi.fn<() => Promise<RunTarget>>(),
  runs: vi.fn<() => Promise<AgentRun[]>>(),
  ask: vi.fn<() => Promise<RunAsked | null>>(),
  again: vi.fn<() => Promise<RunChanged | null>>(),
  result: vi.fn<() => Promise<RunResult | null>>(),
}));
vi.mock("$shared/ipc/bindings", async () => {
  const { mockComposerBindings } = await import("./composer-fixtures");
  return mockComposerBindings({
    faviconProbe: async () => true,
    workCall: native.call,
    agentRunsTarget: native.target,
    agentRuns: native.runs,
    agentRunAsk: native.ask,
    agentRunAgain: native.again,
    agentRunResult: native.result,
  });
});

const PROFILE = "runs-look-profile";
const SHOTS = "../../../../../target/look/runs";
const TEXT = "Find the opening hours of the three museums near the station";
const ANSWER = `Opening hours, as their own pages say them today:

City Museum: Tuesday to Sunday, 10:00 to 17:00
Museum of Glass: daily, 9:30 to 18:00
House of Maps: Wednesday to Saturday, 11:00 to 16:00

Source: https://example.com/museums`;

beforeEach(async () => {
  await page.viewport(1200, 800);
  native.runs.mockResolvedValue([]);
  native.target.mockResolvedValue(target());
  native.result.mockResolvedValue({ text: ANSWER, problem: null });
  native.call.mockResolvedValue({
    version: 1,
    profile: PROFILE,
    reply: { kind: "error", error: "not_found" },
  });
});

const settle = () => new Promise((done) => setTimeout(done, 450));
async function shoot(root: HTMLElement, name: string) {
  for (const theme of ["light", "dark"]) {
    document.documentElement.dataset.theme = theme;
    await settle();
    await page.elementLocator(root).screenshot({ path: `${SHOTS}/${name}-${theme}.png` });
  }
}

test("the ask bar with a choice of computers", async () => {
  native.target.mockResolvedValue(target({ chosen: false }));
  const on = await stage(PROFILE);
  await on.field.fill(TEXT);
  const picker = page.getByRole("combobox", { name: "Runs on" });
  await expect.element(picker).toBeVisible();
  await shoot(on.root, "bar-here");
  agentRuns.picks.set("work", "first");
  await expect.element(picker).toHaveTextContent("my-mac");
  await shoot(on.root, "bar-first");
  await picker.click();
  await expect.element(page.getByRole("option", { name: "This computer" })).toBeVisible();
  await shoot(document.body, "bar-menu-open");
  await userEvent.keyboard("{Escape}");
  native.ask.mockReturnValueOnce(new Promise(() => {}));
  await on.field.click();
  await userEvent.keyboard("{Enter}");
  await expect.poll(() => on.notice()?.textContent).toBe("Asking my-mac…");
  await shoot(on.root, "bar-sending");
  await on.close();
});

test("what the bar says when a request cannot go", async () => {
  const before: [string, Partial<RunTarget>, string][] = [
    ["notice-too-long", {}, "Find it. ".repeat(910) + "ä".repeat(60)],
    ["notice-room-keys", { blocked: reason("room_keys") }, TEXT],
    ["notice-not-chosen", { blocked: reason("not_chosen") }, TEXT],
    ["notice-doubt", { doubt: "away" }, TEXT],
  ];
  for (const [name, more, text] of before) {
    native.target.mockResolvedValue(target(more));
    const on = await stage(PROFILE);
    await on.field.fill(text);
    await expect.poll(() => on.notice()?.textContent).not.toBe("");
    await shoot(on.root, name);
    await on.close();
  }
  native.target.mockResolvedValue(target());
  const after: [string, RunReason][] = [
    ["notice-files", reason("has_files")],
    ["notice-unreachable", reason("unreachable")],
    ["notice-clock", reason("clock", { clock: true })],
    ["notice-still-asked", reason("still_asked", { run: "r1" })],
  ];
  for (const [name, problem] of after) {
    const on = await stage(PROFILE);
    const runs = problem.run ? [aRun()] : [];
    native.runs.mockResolvedValue(runs);
    native.ask.mockResolvedValueOnce({ run: null, problem, runs });
    await on.field.fill(TEXT);
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => on.notice()?.textContent).not.toContain("Goes to");
    await expect.element(page.getByRole("button", { name: "Send to my-mac" })).toBeEnabled();
    await shoot(on.root, name);
    await on.close();
  }
  const on = await stage(PROFILE);
  const refused = ended("refused_cap_reached", { cost: { kind: "counted", micro_usd: 0 } });
  native.runs.mockResolvedValue([refused]);
  native.ask.mockResolvedValueOnce({ run: "r1", problem: null, runs: [refused] });
  await on.field.fill(TEXT);
  await userEvent.keyboard("{Enter}");
  await expect.element(page.getByRole("button", { name: "Run it here" })).toBeVisible();
  await shoot(on.root, "notice-refused");
  await on.close();
});

const LONG = Array.from({ length: 30 }, (_, at) => `${at + 1}. ${ANSWER.split("\n")[2]}`).join(
  "\n",
);
const over = { again: { kind: "never", word: "text_gone" } } as const;
const states: [string, AgentRun][] = [
  ["run-no-word-yet", aRun({ phase: "no_word_yet", cost: { kind: "unknown" } })],
  ["run-working", aRun()],
  ["run-stopping", aRun({ phase: "stopping", can_stop: false })],
  ["run-fetching", aRun({ ...over, phase: "fetching", can_stop: false, cost: found().cost })],
  ["run-found", found()],
  ["run-damaged", ended("result_damaged", over)],
  ["run-gone", ended("result_gone", over)],
  ["run-refused", ended("refused_not_allowed", { cost: { kind: "counted", micro_usd: 0 } })],
  [
    "run-stopped-alone",
    ended("stopped_alone", { reason: reason("stopped_alone", { clock: true }) }),
  ],
  ["run-failed", ended("failed_model")],
  ["run-no-word", ended("no_word", { cost: { kind: "unknown" } })],
  ["run-no-word-text-gone", ended("no_word", { ...over, cost: { kind: "unknown" } })],
];

test("one run in each state, and the list of them", async () => {
  const on = await stage(PROFILE);
  native.runs.mockResolvedValue(
    states.map(([, run], at) => ({ ...run, run: `r${at}`, room: at % 3 ? "Work" : "Trips" })),
  );
  await agentRuns.read();
  await page.getByRole("button", { name: /On my-mac/ }).click();
  await expect.element(page.getByRole("listitem").first()).toBeVisible();
  await shoot(on.root, "runs-list");
  await on.close();

  for (const [name, run] of states) {
    const on = await stage(PROFILE);
    native.runs.mockResolvedValue([run]);
    await agentRuns.read();
    await page.getByRole("button", { name: /On my-mac/ }).click();
    await expect.element(page.getByRole("heading", { name: "Work", exact: true })).toBeVisible();
    await shoot(on.root, name);
    if (name === "run-found") {
      await page.getByRole("button", { name: "Let go" }).click();
      await shoot(on.root, "run-let-go-ask");
    }
    if (name === "run-failed") {
      native.again.mockReturnValueOnce(new Promise(() => {}));
      await page.getByRole("button", { name: "Try again" }).click();
      await shoot(on.root, "run-again-pending");
    }
    await on.close();
  }
}, 120_000);

test("a long result, a narrow window in German, and forced colours", async () => {
  native.result.mockResolvedValue({ text: LONG, problem: null });
  const on = await stage(PROFILE);
  native.runs.mockResolvedValue([found()]);
  await agentRuns.read();
  await page.getByRole("button", { name: /On my-mac/ }).click();
  await expect.element(page.getByRole("region", { name: "Result from my-mac" })).toBeVisible();
  await shoot(on.root, "run-found-long");
  await on.close();

  native.result.mockResolvedValue({ text: ANSWER, problem: null });
  await applyLanguage("de");
  try {
    await page.viewport(640, 800);
    const on = await stage(PROFILE);
    on.root.style.width = "620px";
    await agentRuns.read();
    await page.getByRole("button", { name: /Auf my-mac/ }).click();
    await expect.element(page.getByRole("region", { name: "Ergebnis von my-mac" })).toBeVisible();
    await shoot(on.root, "run-found-de-narrow");
    await on.close();
  } finally {
    await applyLanguage("en");
  }
});
