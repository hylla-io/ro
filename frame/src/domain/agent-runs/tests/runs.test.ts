import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AgentRun, RunAsked, RunChanged } from "$shared/ipc/bindings";
import { RunNews } from "../news";
import { AgentRuns } from "../runs.svelte";
import { aRun, ended, found, reason } from "$shared/lib/tests/agent-runs";

const native = vi.hoisted(() => ({
  agentRuns: vi.fn<() => Promise<AgentRun[] | null>>(),
  agentRunAsk: vi.fn<() => Promise<RunAsked | null>>(),
  agentRunAgain: vi.fn<() => Promise<RunChanged | null>>(),
  agentRunLetGo: vi.fn<() => Promise<RunChanged | null>>(),
}));
vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings(native);
});

beforeEach(() => {
  vi.useFakeTimers();
  const page = Object.assign(new EventTarget(), { visibilityState: "visible" });
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", new EventTarget());
});
afterEach(() => {
  vi.useRealTimers();
  for (const call of Object.values(native)) call.mockReset();
});

const settle = () => vi.advanceTimersByTimeAsync(0);

describe("the work sent to the first computer", () => {
  it("reads again only while a run is unsettled and something shows it", async () => {
    const runs = new AgentRuns();
    native.agentRuns.mockResolvedValue([aRun()]);
    const stop = runs.watch();
    const other = runs.watch();
    await settle();
    expect(native.agentRuns).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(3000);
    expect(native.agentRuns).toHaveBeenCalledTimes(3);
    native.agentRuns.mockResolvedValue([found()]);
    await vi.advanceTimersByTimeAsync(3000);
    expect(runs.runs[0]?.phase).toBe("found");
    await vi.advanceTimersByTimeAsync(30_000);
    expect(native.agentRuns).toHaveBeenCalledTimes(4);

    window.dispatchEvent(new Event("focus"));
    expect(native.agentRuns).toHaveBeenCalledTimes(5);
    stop();
    stop();
    window.dispatchEvent(new Event("focus"));
    expect(native.agentRuns).toHaveBeenCalledTimes(6);
    other();
    window.dispatchEvent(new Event("focus"));
    await vi.advanceTimersByTimeAsync(30_000);
    expect(native.agentRuns).toHaveBeenCalledTimes(6);
  });

  it("never lets a read begun before an answer undo it", async () => {
    const runs = new AgentRuns();
    let old!: (runs: AgentRun[]) => void;
    native.agentRuns.mockReturnValueOnce(new Promise((done) => (old = done)));
    const reading = runs.read();
    native.agentRunLetGo.mockResolvedValue({ problem: null, runs: [] });
    await runs.letGo("r1");
    old([found()]);
    await reading;
    expect(runs.runs).toEqual([]);
  });

  it("keeps why a request did not go, with the request it is true of", async () => {
    const runs = new AgentRuns();
    native.agentRunAsk.mockResolvedValue({ run: null, problem: reason("too_long"), runs: [] });
    expect(await runs.ask("work", "Find it", 0)).toBeNull();
    expect(runs.unsent.get("work")).toEqual({ why: reason("too_long"), text: "Find it", files: 0 });
    native.agentRunAsk.mockResolvedValue({ run: "r1", problem: null, runs: [aRun()] });
    expect(await runs.ask("work", "Find it", 0)).toBe("r1");
    expect(runs.unsent.has("work")).toBe(false);
    expect(runs.runs).toHaveLength(1);
    // No answer at all: nobody can say whether it went, so the list is read.
    native.agentRunAsk.mockResolvedValue(null);
    native.agentRuns.mockResolvedValue([aRun({ run: "r2" })]);
    expect(await runs.ask("work", "Find it", 0)).toBeNull();
    expect(runs.unsent.get("work")?.why).toBe("unknown");
    expect(runs.runs[0]?.run).toBe("r2");
  });

  it("keeps a refused request with its run, until that run moves on", async () => {
    const runs = new AgentRuns();
    const refused = ended("refused_busy");
    native.agentRunAsk.mockResolvedValue({ run: "r1", problem: null, runs: [refused] });
    expect(await runs.ask("work", "Find it", 0)).toBeNull();
    expect(runs.unsent.get("work")).toEqual({
      why: reason("refused_busy"),
      text: "Find it",
      files: 0,
      run: "r1",
    });
    native.agentRuns.mockResolvedValue([refused]);
    await runs.read();
    expect(runs.unsent.has("work")).toBe(true);
    native.agentRuns.mockResolvedValue([aRun({ attempt: 2 })]);
    await runs.read();
    expect(runs.unsent.has("work")).toBe(false);
  });

  it("forgets what an act came to once the run moves on, not when a minute passed", async () => {
    const runs = new AgentRuns();
    runs.runs = [ended("no_word")];
    const problem = reason("again_no_word");
    native.agentRunAgain.mockResolvedValue({ problem, runs: [ended("no_word")] });
    await runs.again("r1");
    native.agentRuns.mockResolvedValue([ended("no_word", { goes_at: 1 })]);
    await runs.read();
    expect(runs.outcomes.get("r1")).toEqual(problem);
    native.agentRuns.mockResolvedValue([found()]);
    await runs.read();
    expect(runs.outcomes.has("r1")).toBe(false);
  });

  it("sends one request of a room at a time", async () => {
    const runs = new AgentRuns();
    native.agentRunAsk.mockReturnValue(new Promise(() => {}));
    void runs.ask("work", "Find it", 0);
    expect(await runs.ask("work", "Find it", 0)).toBeNull();
    expect(native.agentRunAsk).toHaveBeenCalledTimes(1);
  });

  it("does one thing to a run at a time, and takes what began from the list", async () => {
    const runs = new AgentRuns();
    runs.runs = [ended("stopped_slept")];
    let answer!: (changed: RunChanged) => void;
    native.agentRunAgain.mockReturnValueOnce(new Promise((done) => (answer = done)));
    const again = runs.again("r1");
    expect(runs.busy.has("r1")).toBe(true);
    await runs.letGo("r1");
    await runs.again("r1");
    expect(native.agentRunLetGo).not.toHaveBeenCalled();
    expect(native.agentRunAgain).toHaveBeenCalledTimes(1);
    answer({ problem: null, runs: [found()] });
    await again;
    expect(runs.outcomes.get("r1")).toBe("was_done");
    expect(runs.busy.size).toBe(0);

    runs.runs = [ended("stopped_slept")];
    native.agentRunAgain.mockResolvedValueOnce({
      problem: null,
      runs: [aRun({ attempt: 2, phase: "no_word_yet" })],
    });
    await runs.again("r1");
    expect(runs.outcomes.get("r1")).toBe("asked_again");

    native.agentRunAgain.mockResolvedValueOnce({
      problem: null,
      runs: [ended("refused_busy", { attempt: 3 })],
    });
    await runs.again("r1");
    expect(runs.outcomes.has("r1")).toBe(false);
  });
});

describe("what is said aloud", () => {
  it("is a change of a run, never what was there or a minute that passed", () => {
    const news = new RunNews();
    expect(news.next([aRun()])).toEqual([]);
    expect(news.next([aRun({ again: { kind: "after", ms: 1 } })])).toEqual([]);
    expect(news.next([found()])).toHaveLength(1);
    expect(news.next([found(), aRun({ run: "r2" })]).map((run) => run.run)).toEqual(["r2"]);
  });
});
