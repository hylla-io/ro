import "$styles/global.css";
import { beforeEach, expect, test, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { OwnedObjects } from "$domain/resources";
import type { AgentRun, RunAsked, RunTarget } from "$shared/ipc/bindings";
import { claims } from "$shared/lib/tests/names";
import { pressTab } from "$shared/testing/keyboard";
import { aRun, ended, reason } from "$shared/lib/tests/agent-runs";
import { projection } from "./environment-fixtures";
import { stage, target } from "./remote-stage";
import "../components/WorkCanvas.svelte";
import "../components/remote/RunsSheet.svelte";

const native = vi.hoisted(() => ({
  call: vi.fn(),
  target: vi.fn<() => Promise<RunTarget>>(),
  runs: vi.fn<() => Promise<AgentRun[]>>(),
  ask: vi.fn<(space: string, text: string, files: number) => Promise<RunAsked | null>>(),
  command: vi.fn(async () => ({ accepted: true, operation_id: null })),
}));
vi.mock("$shared/ipc/bindings", async () => {
  const { mockComposerBindings } = await import("./composer-fixtures");
  return mockComposerBindings({
    faviconProbe: async () => true,
    workCall: native.call,
    agentRunsTarget: native.target,
    agentRuns: native.runs,
    agentRunAsk: native.ask,
    runCommand: native.command,
  });
});

const PROFILE = "runs-on-profile";
beforeEach(async () => {
  await page.viewport(1200, 800);
  for (const call of [native.target, native.runs, native.ask]) call.mockReset();
  native.command.mockClear();
  native.runs.mockResolvedValue([]);
  native.target.mockResolvedValue(target());
  native.call.mockResolvedValue({
    version: 1,
    profile: PROFILE,
    reply: { kind: "error", error: "not_found" },
  });
});

const picker = () => page.getByRole("combobox", { name: "Runs on" });

test("a room that sends its work to the first computer starts there, and one that does not starts here", async () => {
  for (const [chosen, text] of [
    [true, "my-mac"],
    [false, "This computer"],
  ] as const) {
    native.target.mockResolvedValue(target({ chosen }));
    const on = await stage(PROFILE);
    await on.field.fill("Find the opening hours");
    await expect.element(picker()).toHaveTextContent(text);
    await expect
      .element(page.getByRole("button", { name: chosen ? "Send to my-mac" : "Send", exact: true }))
      .toBeEnabled();
    await on.close();
  }
});

test("there is no choice on the first computer, nor while a request that runs here is continued", async () => {
  native.target.mockResolvedValue({ first: null, chosen: false, blocked: null, doubt: null });
  const alone = await stage(PROFILE);
  await alone.field.fill("Find the opening hours");
  await expect.element(page.getByRole("button", { name: "Send", exact: true })).toBeEnabled();
  await expect.element(picker()).not.toBeInTheDocument();
  await alone.close();

  native.target.mockResolvedValue(target());
  const on = await stage(PROFILE);
  await on.field.fill("Find the opening hours");
  await expect.element(picker()).toBeVisible();
  on.objective.selected = "objective";
  on.objective.projection = { ...projection, work: { ...projection.work, profile: PROFILE } };
  on.session.snapshot = {
    ...on.session.snapshot!,
    elements: [
      { id: "card", area: null, reference: { kind: "objective", objective: "objective" } },
    ],
  };
  await expect.element(picker()).not.toBeInTheDocument();
  await on.close();
});

test("a request goes with its words, and the list alone says where it stands", async () => {
  const on = await stage(PROFILE);
  let answer!: (asked: RunAsked) => void;
  native.ask.mockReturnValueOnce(new Promise((done) => (answer = done)));
  await on.field.fill("Find the opening hours");
  await expect
    .poll(() => on.notice()?.textContent)
    .toBe("Goes to my-mac and uses its AI keys. It can search and read public pages only.");
  await userEvent.keyboard("{Enter}");
  await expect.poll(() => on.notice()?.textContent).toBe("Asking my-mac…");
  expect(native.ask).toHaveBeenCalledWith("work", "Find the opening hours", 0);
  await expect.element(page.getByRole("button", { name: "Send to my-mac" })).toBeDisabled();
  await expect.element(on.field).toHaveValue("Find the opening hours");
  answer({ run: "r1", problem: null, runs: [aRun({ phase: "no_word_yet" })] });
  await expect.element(on.field).toHaveValue("");
  await expect.element(page.getByRole("button", { name: "On my-mac: sent" })).toBeVisible();
  await expect
    .element(page.getByText("Sent. my-mac has not said yet that it has it."))
    .toBeInTheDocument();
  expect(on.create).not.toHaveBeenCalled();
  await on.close();
});

test("a long name is cut short before the word that says where the work stands", async () => {
  native.runs.mockResolvedValue([
    aRun({ name: claims("my-mac-with-a-rather-long-name-for-a-computer") }),
  ]);
  const on = await stage(PROFILE);
  const button = page.getByRole("button", { name: /working$/ });
  await expect.element(button).toBeVisible();
  const element = button.element();
  const texts = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
  const range = document.createRange();
  for (let node = texts.nextNode(); node; node = texts.nextNode()) {
    const at = node.textContent?.indexOf("working") ?? -1;
    if (at < 0) continue;
    range.setStart(node, at);
    range.setEnd(node, at + "working".length);
  }
  const word = range.getBoundingClientRect();
  expect(word.width).toBeGreaterThan(0);
  expect(word.right).toBeLessThanOrEqual(element.getBoundingClientRect().right);
  await on.close();
});

test("a refusal leaves the words, and running it here starts it here once", async () => {
  const on = await stage(PROFILE);
  native.ask.mockResolvedValue({
    run: null,
    problem: reason("unreachable", { clock: false }),
    runs: [],
  });
  await on.field.fill("Find the opening hours");
  await userEvent.keyboard("{Enter}");
  await expect
    .poll(() => on.notice()?.textContent)
    .toContain("This was not sent. Nothing ran and it cost nothing. my-mac did not answer.");
  await expect.element(on.field).toHaveValue("Find the opening hours");
  await expect.element(page.getByRole("button", { name: "Try again" })).toBeVisible();
  await page.getByRole("button", { name: "Run it here" }).click();
  await expect.poll(() => on.create.mock.calls.length).toBe(1);
  expect(on.create.mock.calls[0]?.[0]).toBe("Find the opening hours");
  expect(native.ask).toHaveBeenCalledTimes(1);
  await on.close();
});

test("a request my-mac refuses keeps its words, says so once, and can run here", async () => {
  const on = await stage(PROFILE);
  const refused = ended("refused_cap_reached", { cost: { kind: "counted", micro_usd: 0 } });
  native.ask.mockResolvedValue({ run: "r1", problem: null, runs: [refused] });
  native.runs.mockResolvedValue([refused]);
  await on.field.fill("Find the opening hours");
  await userEvent.keyboard("{Enter}");
  await expect
    .poll(() => on.notice()?.textContent)
    .toContain("my-mac did not start it. It cost nothing. This computer has used");
  await expect.element(on.field).toHaveValue("Find the opening hours");
  await expect.element(page.getByRole("button", { name: "On my-mac: not started" })).toBeVisible();
  const voices = [...on.root.querySelectorAll("[role=status]")];
  expect(voices.filter((each) => each.textContent?.includes("did not start it"))).toHaveLength(1);
  await page.getByRole("button", { name: "Run it here" }).click();
  await expect.poll(() => on.create.mock.calls.length).toBe(1);
  expect(native.ask).toHaveBeenCalledTimes(1);
  await on.close();
});

test("a refusal is said no more once that request is asked for again", async () => {
  const on = await stage(PROFILE);
  const refused = ended("refused_busy");
  native.ask.mockResolvedValue({ run: "r1", problem: null, runs: [refused] });
  await on.field.fill("Find the opening hours");
  await userEvent.keyboard("{Enter}");
  await expect.element(page.getByRole("button", { name: "Run it here" })).toBeVisible();
  native.runs.mockResolvedValue([aRun({ attempt: 2 })]);
  window.dispatchEvent(new Event("focus"));
  await expect.element(page.getByRole("button", { name: "Run it here" })).not.toBeInTheDocument();
  await expect.poll(() => on.notice()?.textContent).toContain("Goes to my-mac");
  await on.close();
});

test("a refusal is forgotten once the field is cleared, and a request nobody can tell of is not", async () => {
  const on = await stage(PROFILE);
  const refused = ended("refused_busy");
  native.ask.mockResolvedValueOnce({ run: "r1", problem: null, runs: [refused] });
  native.runs.mockResolvedValue([refused]);
  await on.field.fill("Find the opening hours");
  await userEvent.keyboard("{Enter}");
  await expect.poll(() => on.notice()?.textContent).toContain("my-mac did not start it.");
  await on.field.fill("");
  await expect.poll(() => on.notice()?.textContent).toBe("");
  await on.field.fill("Find the opening hours");
  await expect.poll(() => on.notice()?.textContent).toContain("Goes to my-mac");
  expect(on.notice()?.textContent).not.toContain("did not start it");

  native.ask.mockResolvedValueOnce(null);
  await userEvent.keyboard("{Enter}");
  await expect.poll(() => on.notice()?.textContent).toContain("ro cannot tell whether");
  await on.field.fill("");
  await expect.poll(() => on.notice()?.textContent).toBe("");
  await on.field.fill("Find the opening hours");
  await expect.poll(() => on.notice()?.textContent).toContain("ro cannot tell whether");
  await on.close();
});

test("a way out that goes by itself leaves the focus in the field", async () => {
  // The way is free again; or the first computer is no more, and the notice goes whole.
  const after: RunTarget[] = [target(), { first: null, chosen: false, blocked: null, doubt: null }];
  for (const next of after) {
    native.target.mockResolvedValue(target({ blocked: reason("sync_off") }));
    const on = await stage(PROFILE);
    await on.field.fill("Find the opening hours");
    const here = page.getByRole("button", { name: "Run it here" });
    await expect.element(here).toBeVisible();
    (here.element() as HTMLElement).focus();
    expect(document.activeElement).toBe(here.element());
    native.target.mockResolvedValue(next);
    window.dispatchEvent(new Event("focus"));
    await expect.element(here).not.toBeInTheDocument();
    await expect.poll(() => document.activeElement).toBe(on.field.element());
    await on.close();
  }
});

test("a way out that goes takes no focus from elsewhere", async () => {
  native.target.mockResolvedValue(target({ blocked: reason("sync_off") }));
  const on = await stage(PROFILE);
  await on.field.fill("Find the opening hours");
  const here = page.getByRole("button", { name: "Run it here" });
  await expect.element(here).toBeVisible();
  (here.element() as HTMLElement).focus();
  (here.element() as HTMLElement).blur();
  native.target.mockResolvedValue(target());
  window.dispatchEvent(new Event("focus"));
  await expect.element(here).not.toBeInTheDocument();
  await new Promise((done) => setTimeout(done, 50));
  expect(document.activeElement).toBe(document.body);
  await on.close();
});

test("a request that starts here is not sent away too while a block is still being saved", async () => {
  native.target.mockResolvedValue(target({ chosen: false }));
  const on = await stage(PROFILE);
  let saved!: (ok: boolean) => void;
  const flush = vi
    .spyOn(OwnedObjects.prototype, "flushAll")
    .mockReturnValueOnce(new Promise((done) => (saved = done)));
  try {
    await on.field.fill("Find the opening hours");
    await expect.element(picker()).toBeVisible();
    await userEvent.keyboard("{Enter}");
    await expect.poll(() => flush.mock.calls.length).toBe(1);
    await picker().click();
    await page.getByRole("option", { name: "my-mac" }).click();
    await expect.element(picker()).toHaveTextContent("my-mac");
    await on.field.click();
    await userEvent.keyboard("{Enter}");
    // Time for a second start to show itself.
    await new Promise((done) => setTimeout(done, 50));
    expect(native.ask).not.toHaveBeenCalled();
    saved(true);
    await expect.poll(() => on.create.mock.calls.length).toBe(1);
    expect(native.ask).not.toHaveBeenCalled();
  } finally {
    flush.mockRestore();
    await on.close();
  }
});

test("while my-mac is asked nothing starts here, whichever computer is picked", async () => {
  const on = await stage(PROFILE);
  let answer!: (asked: RunAsked | null) => void;
  native.ask.mockReturnValueOnce(new Promise((done) => (answer = done)));
  await on.field.fill("Find the opening hours");
  await userEvent.keyboard("{Enter}");
  await expect.poll(() => on.notice()?.textContent).toBe("Asking my-mac…");
  await picker().click();
  await page.getByRole("option", { name: "This computer" }).click();
  await expect.element(picker()).toHaveTextContent("This computer");
  await expect.element(page.getByRole("button", { name: "Send", exact: true })).toBeDisabled();
  expect(on.notice()?.textContent).toBe("Asking my-mac…");
  await on.field.click();
  await userEvent.keyboard("{Enter}");
  expect(on.create).not.toHaveBeenCalled();
  // Nobody can tell whether it went: that stays said, so it is not begun twice unseen.
  answer(null);
  await expect.poll(() => on.notice()?.textContent).toContain("ro cannot tell whether");
  expect(on.create).not.toHaveBeenCalled();
  await on.close();
});

test("what stands in the way is said before it is sent, each with its way out", async () => {
  native.target.mockResolvedValue(target({ blocked: reason("room_keys") }));
  const on = await stage(PROFILE);
  await on.field.fill("Find the opening hours");
  await expect.poll(() => on.notice()?.textContent).toContain("This room uses its own key set");
  expect(on.notice()?.textContent).not.toContain("not sent");
  await page.getByRole("button", { name: "Edit Room…" }).click();
  expect(native.command).toHaveBeenCalledWith("space.edit");

  // Too long is too long here as well: there is no such way out.
  await on.field.fill("ä".repeat(5000));
  await expect
    .poll(() => on.notice()?.textContent)
    .toBe("The request is too long. Shorten it, then send it again.");
  await expect.element(page.getByRole("button", { name: "Run it here" })).not.toBeInTheDocument();
  await on.close();
});

test("a request already sent points to its run only when the list has it", async () => {
  const on = await stage(PROFILE);
  const same = reason("still_asked", { run: "r1" });
  native.ask.mockResolvedValue({ run: null, problem: same, runs: [] });
  await on.field.fill("Find the opening hours");
  await userEvent.keyboard("{Enter}");
  await expect.poll(() => on.notice()?.textContent).toContain("You already sent this request");
  await expect.element(page.getByRole("button", { name: "Show it" })).not.toBeInTheDocument();
  native.runs.mockResolvedValue([aRun()]);
  window.dispatchEvent(new Event("focus"));
  await page.getByRole("button", { name: "Show it" }).click();
  const sheet = page.getByRole("dialog", { name: "Work on your first computer" });
  await expect.element(sheet.getByText("my-mac said that it is working on it.")).toBeVisible();
  await on.close();
});

test("the keys reach the way out, the field, the choice and Send in that order", async () => {
  native.target.mockResolvedValue(target({ blocked: reason("not_chosen") }));
  const on = await stage(PROFILE);
  await on.field.fill("Find the opening hours");
  const here = page.getByRole("button", { name: "Run it here" });
  await expect.element(here).toBeVisible();
  (here.element() as HTMLElement).focus();
  const seen: string[] = [];
  for (let step = 0; step < 6; step += 1) {
    await pressTab();
    const at = document.activeElement!;
    seen.push(at.getAttribute("aria-label") ?? at.tagName);
  }
  expect(seen.filter((name) => ["TEXTAREA", "Runs on", "Send to my-mac"].includes(name))).toEqual([
    "TEXTAREA",
    "Runs on",
    "Send to my-mac",
  ]);

  // The choice by the keys alone; the bar stays open around its menu.
  (picker().element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  await userEvent.keyboard("{ArrowUp}{Enter}");
  await expect.element(picker()).toHaveTextContent("This computer");
  await expect.element(page.getByRole("button", { name: "Send", exact: true })).toBeEnabled();
  await expect.poll(() => on.notice()?.textContent).toBe("");
  await on.close();
});
