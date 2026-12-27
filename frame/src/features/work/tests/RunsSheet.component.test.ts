import "$styles/global.css";
import { beforeEach, expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
import { agentRuns } from "$domain/agent-runs";
import { aRun, ended, found, reason } from "$shared/lib/tests/agent-runs";
import type { AgentRun, RunChanged, RunResult } from "$shared/ipc/bindings";
import { pressTab } from "$shared/testing/keyboard";
import RunsSheet from "../components/remote/RunsSheet.svelte";

const native = vi.hoisted(() => ({
  agentRuns: vi.fn<() => Promise<AgentRun[] | null>>(),
  agentRunStop: vi.fn<(run: string) => Promise<RunChanged | null>>(),
  agentRunAgain: vi.fn<(run: string) => Promise<RunChanged | null>>(),
  agentRunFetch: vi.fn<(run: string) => Promise<RunChanged | null>>(),
  agentRunLetGo: vi.fn<(run: string) => Promise<RunChanged | null>>(),
  agentRunResult: vi.fn<(run: string) => Promise<RunResult | null>>(),
}));
vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings(native);
});

beforeEach(() => {
  for (const call of Object.values(native)) call.mockReset();
  agentRuns.outcomes.clear();
  agentRuns.busy.clear();
});

async function show(runs: AgentRun[], start: string | null = null) {
  agentRuns.runs = runs;
  native.agentRuns.mockResolvedValue(runs);
  const screen = await render(RunsSheet, {
    start,
    room: "Work",
    onsettings: vi.fn(),
    onroom: vi.fn(),
  });
  return { ...screen, said: () => screen.container.querySelector(".sheet > [role=status]") };
}
const button = (name: string) => page.getByRole("button", { name, exact: true });

test("Try again is off while it is on its way, keeps the focus, and says what the list says", async () => {
  const on = await show([ended("stopped_slept")], "r1");
  let answer!: (changed: RunChanged) => void;
  native.agentRunAgain.mockReturnValueOnce(new Promise((done) => (answer = done)));
  await button("Try again").click();
  await expect.element(button("Try again")).toHaveAttribute("aria-disabled", "true");
  await expect.element(button("Let go")).toHaveAttribute("aria-disabled", "true");
  (button("Try again").element() as HTMLElement).click();
  (button("Let go").element() as HTMLElement).click();
  expect(native.agentRunAgain).toHaveBeenCalledTimes(1);
  expect(native.agentRunLetGo).not.toHaveBeenCalled();
  native.agentRunResult.mockResolvedValue({ text: "Open from nine.", problem: null });
  answer({ problem: null, runs: [found()] });
  await expect
    .poll(() => on.said()?.textContent)
    .toBe("Nothing new was started: the first try had finished.");
  await expect.element(page.getByText("Open from nine.")).toBeVisible();
});

test("an answer nobody can tell from silence is not called silence", async () => {
  const run = ended("no_word");
  const on = await show([run], "r1");
  native.agentRunAgain.mockResolvedValue({ problem: reason("again_no_word"), runs: [run] });
  await button("Try again").click();
  await expect
    .poll(() => on.said()?.textContent)
    .toBe("Nothing new was started. my-mac did not answer, or the work is still running there.");
});

test("a run that may still go on cannot be asked for again, and says until when", async () => {
  await show([aRun({ again: { kind: "after", ms: 540_000 } })], "r1");
  await expect.element(page.getByText("It can take up to 9 minutes more.")).toBeVisible();
  await expect.element(button("Try again")).not.toBeInTheDocument();
  await expect.element(button("Let go")).not.toBeInTheDocument();
});

const sent = aRun({ attempt: 2, phase: "no_word_yet" });
const damaged = ended("result_damaged", { again: { kind: "never", word: "text_gone" } });
test.each([
  ["Stop", aRun(), "agentRunStop", aRun({ phase: "stopping", can_stop: false })],
  ["Try again", ended("stopped_slept"), "agentRunAgain", sent],
  ["Get it again", damaged, "agentRunFetch", aRun({ phase: "fetching", can_stop: false })],
] as const)(
  "%s goes once it is pressed, and the focus goes to the heading",
  async (name, run, call, next) => {
    await show([run], "r1");
    native[call].mockResolvedValue({ problem: null, runs: [next] });
    (button(name).element() as HTMLElement).focus();
    await userEvent.keyboard("{Enter}");
    await expect.element(button(name)).not.toBeInTheDocument();
    await expect.element(page.getByRole("heading", { name: "Work" })).toHaveFocus();
  },
);

test("a button that goes by itself takes no focus with it, and one that stays keeps it", async () => {
  await show([aRun(), aRun({ run: "r2" })], "r1");
  (button("Stop").element() as HTMLElement).focus();
  agentRuns.runs = [aRun({ again: { kind: "after", ms: 60_000 } }), aRun({ run: "r2" })];
  await expect.element(page.getByText("It can take up to 1 minute more.")).toBeVisible();
  await expect.element(button("Stop")).toHaveFocus();
  agentRuns.runs = [ended("failed_model"), aRun({ run: "r2" })];
  await expect.element(page.getByRole("heading", { name: "Work" })).toHaveFocus();
  (button("All sent work").element() as HTMLElement).focus();
  agentRuns.runs = [sent, aRun({ run: "r2" })];
  await expect.element(page.getByText("Sent. my-mac has not said yet").last()).toBeVisible();
  await expect.element(button("All sent work")).toHaveFocus();
});

test("after Try again each later state is said once, and the old line goes", async () => {
  const on = await show([ended("stopped_slept")], "r1");
  const look = async (runs: AgentRun[]) => {
    native.agentRuns.mockResolvedValue(runs);
    await agentRuns.read();
  };
  native.agentRunAgain.mockResolvedValue({ problem: null, runs: [sent] });
  await button("Try again").click();
  await expect.poll(() => on.said()?.textContent).toBe("Asked my-mac again.");
  await look([aRun({ attempt: 2 })]);
  await expect.poll(() => on.said()?.textContent).toBe("my-mac said that it is working on it.");
  await expect.element(page.getByText("Asked my-mac again.")).not.toBeInTheDocument();
  native.agentRunResult.mockResolvedValue({ text: "Open from nine.", problem: null });
  await look([found({ attempt: 2 })]);
  await expect.poll(() => on.said()?.textContent).toBe("Done. The result is here.");
});

test("what is said of an earlier try is not said again when the run is opened", async () => {
  const runs = [ended("stopped_slept"), aRun({ run: "r2", room: "Trips" })];
  agentRuns.outcomes.set("r1", "unknown");
  const on = await show(runs);
  await page.getByRole("button", { name: /^Work/ }).click();
  await expect.element(page.getByText("ro cannot tell whether that went through.")).toBeVisible();
  expect(on.said()?.textContent).toBe("");
});

test.each([
  [{ kind: "now" }, true],
  [{ kind: "never", word: "text_gone" }, false],
  [{ kind: "never", word: "was_stopped" }, false],
] as const)("a silent end offers Try again only where it is: %o", async (again, there) => {
  await show([ended("no_word", { again, cost: { kind: "unknown" } })], "r1");
  await expect.element(page.getByText("my-mac never said how this ended")).toBeVisible();
  expect(page.getByText("If you try again").elements()).toHaveLength(there ? 1 : 0);
  expect(button("Try again").elements()).toHaveLength(there ? 1 : 0);
  await expect.element(button("Let go")).toBeVisible();
});

test("a result is deleted only when asked twice, and the focus goes on to the next run", async () => {
  native.agentRunResult.mockResolvedValue({ text: "Open from nine.", problem: null });
  await show([found(), ended("failed_model", { run: "r2", room: "Trips" })], "r1");
  await button("Let go").click();
  await expect.element(button("Keep it")).toHaveFocus();
  await userEvent.keyboard("{Enter}");
  await expect.element(button("Let go")).toHaveFocus();
  expect(native.agentRunLetGo).not.toHaveBeenCalled();
  await userEvent.keyboard("{Enter}");
  native.agentRunLetGo.mockResolvedValue({
    problem: null,
    runs: [ended("failed_model", { run: "r2", room: "Trips" })],
  });
  await button("Delete").click();
  await expect.element(page.getByRole("button", { name: /Trips/ })).toHaveFocus();
  // One without a result goes at once; then the heading is all there is.
  await userEvent.keyboard("{Enter}");
  await expect.element(page.getByRole("heading", { name: "Trips" })).toHaveFocus();
  native.agentRunLetGo.mockResolvedValue({ problem: null, runs: [] });
  await button("Let go").click();
  await expect.element(page.getByText("Nothing is listed now.")).toBeVisible();
  await expect
    .element(page.getByRole("heading", { name: "Work on your first computer" }))
    .toHaveFocus();
});

test("only a change is said, not a minute that passed nor what was there", async () => {
  const on = await show([aRun()], "r1");
  expect(on.said()?.textContent).toBe("");
  agentRuns.runs = [aRun({ again: { kind: "after", ms: 60_000 } })];
  await expect.element(page.getByText("It can take up to 1 minute more.")).toBeVisible();
  expect(on.said()?.textContent).toBe("");
  agentRuns.runs = [aRun({ phase: "stopping", can_stop: false })];
  await expect.poll(() => on.said()?.textContent).toContain("You stopped it.");
});

test("a damaged result is fetched again, and its other copy has a day", async () => {
  const on = await show([damaged], "r1");
  await expect
    .element(page.getByText("my-mac keeps its copy for a day after the request.", { exact: false }))
    .toBeVisible();
  native.agentRunFetch.mockResolvedValue({ problem: null, runs: [aRun({ phase: "fetching" })] });
  await button("Get it again").click();
  expect(native.agentRunFetch).toHaveBeenCalledWith("r1");
  await expect
    .poll(() => on.said()?.textContent)
    .toContain("Done on my-mac. The result is on its way.");
});

test("the result of a room that is not in this window is not asked for", async () => {
  await show([found({ room: null })], "r1");
  await expect.element(page.getByText("Open that room to read it.")).toBeVisible();
  expect(native.agentRunResult).not.toHaveBeenCalled();
});

test("the list, a run and the way back are reached by the keys", async () => {
  await show([aRun(), ended("refused_not_sent", { run: "r2", room: "Trips" })]);
  const rows = page.getByRole("listitem").getByRole("button");
  (rows.first().element() as HTMLElement).focus();
  await pressTab();
  await userEvent.keyboard("{Enter}");
  await expect.element(page.getByRole("heading", { name: "Trips" })).toHaveFocus();
  // It is another room's: its settings are not the ones that would open.
  await expect.element(button("Edit Room…")).not.toBeInTheDocument();
  await pressTab();
  await expect.element(button("Try again")).toHaveFocus();
  await pressTab();
  await expect.element(button("Let go")).toHaveFocus();
  await pressTab();
  await expect.element(button("All sent work")).toHaveFocus();
  await userEvent.keyboard("{Enter}");
  await expect.element(page.getByRole("button", { name: /Trips/ })).toHaveFocus();
});
