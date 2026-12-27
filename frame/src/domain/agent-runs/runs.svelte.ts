import {
  commands,
  type AgentRun,
  type RunChanged,
  type RunReason,
  type RunResult,
  type RunTarget,
} from "$shared/ipc/bindings";
import { everyWhileVisible } from "$shared/lib/visible-interval";
import { SvelteMap, SvelteSet } from "svelte/reactivity";
import { standing } from "./news";
import { wasRefused } from "./words";

/** Where the next request of a room goes. */
export type Place = "here" | "first";

/** Why a request did not go; "unknown" when nobody can tell whether it did. */
export type NotSent = RunReason | "unknown";

/** A request that did not go, as it was: what is said of it is true of no other.
 *  `run`: the other computer refused it, and lists it as this run. */
export type Unsent = { why: NotSent; text: string; files: number; run?: string };

/** What the last thing done to a run came to, beyond what the list says. */
export type Outcome = "asked_again" | "was_done" | "unknown" | RunReason;

const PACE = 3000;

/** The phases that change without anything done here. */
const MOVING: ReadonlySet<AgentRun["phase"]> = new Set([
  "no_word_yet",
  "working",
  "stopping",
  "fetching",
]);

const settled = (run: AgentRun) => !MOVING.has(run.phase) && run.again.kind !== "after";

/**
 * The work this computer asked the first computer for. One for the window, so an
 * answer that comes after Work was left is not lost. Nothing here says that work
 * began: only the list does. The text of a result is never kept here.
 */
export class AgentRuns {
  /** The newest first. */
  runs = $state.raw<AgentRun[]>([]);
  /** The rooms whose request is on its way to the first computer. */
  readonly asking = new SvelteSet<string>();
  /** The runs something is being done to: nothing else may be done to them. */
  readonly busy = new SvelteSet<string>();
  /** Each room's last request that did not go, until the next one. */
  readonly unsent = new SvelteMap<string, Unsent>();
  readonly outcomes = new SvelteMap<string, Outcome>();
  /** What was picked for a room; it lasts until the window goes. */
  readonly picks = new SvelteMap<string, Place>();
  private epoch = 0;
  private watchers = 0;
  private stop: (() => void) | null = null;
  private pace: (() => void) | null = null;

  readonly moving = $derived(this.runs.some((run) => !settled(run)));

  /** Reads the list while something shows it: at once, when the window comes
   *  back, and every few seconds while a run may still change. */
  watch(): () => void {
    if (this.watchers++ === 0) {
      const back = () => void this.read();
      window.addEventListener("focus", back);
      this.stop = () => window.removeEventListener("focus", back);
      this.keepPace();
    }
    void this.read();
    let watching = true;
    return () => {
      if (!watching) return;
      watching = false;
      if (--this.watchers > 0) return;
      this.stop?.();
      this.stop = null;
      this.keepPace();
    };
  }

  /** Work left alone wakes for nothing: the clock runs only while a run that is
   *  shown may still change. */
  private keepPace() {
    if (this.watchers > 0 && this.moving) {
      this.pace ??= everyWhileVisible(PACE, () => void this.read());
    } else {
      this.pace?.();
      this.pace = null;
    }
  }

  /** What was said of a run is true only while it stands where it stood. */
  private show(runs: AgentRun[]) {
    const stands = (list: readonly AgentRun[], id: string) => {
      const run = list.find((each) => each.run === id);
      return run && standing(run);
    };
    const moved = (run: string) => stands(this.runs, run) !== stands(runs, run);
    for (const run of [...this.outcomes.keys()]) if (moved(run)) this.outcomes.delete(run);
    for (const [space, { run }] of [...this.unsent])
      if (run && moved(run)) this.unsent.delete(space);
    this.runs = runs;
    this.keepPace();
  }

  async read(): Promise<void> {
    const at = ++this.epoch;
    const runs = await commands.agentRuns().catch(() => null);
    if (runs && at === this.epoch) this.show(runs);
  }

  /** An answer that brings the list is newer than any read begun before it. */
  private take(runs: AgentRun[]) {
    ++this.epoch;
    this.show(runs);
  }

  async target(space: string): Promise<RunTarget | null> {
    return commands.agentRunsTarget(space).catch(() => null);
  }

  /** Sends `text` as a request of `space`; the run's id when it went and was not
   *  refused at once. */
  async ask(space: string, text: string, files: number): Promise<string | null> {
    if (this.asking.has(space)) return null;
    this.asking.add(space);
    this.unsent.delete(space);
    const asked = await commands.agentRunAsk(space, text, files).catch(() => null);
    this.asking.delete(space);
    if (!asked) {
      this.unsent.set(space, { why: "unknown", text, files });
      await this.read();
      return null;
    }
    this.take(asked.runs);
    if (asked.problem) this.unsent.set(space, { why: asked.problem, text, files });
    const run = asked.runs.find((each) => each.run === asked.run);
    if (!run?.reason || !wasRefused(run)) return asked.run;
    this.unsent.set(space, { why: run.reason, text, files, run: run.run });
    return null;
  }

  halt(run: string): Promise<void> {
    return this.change(run, commands.agentRunStop, () => null);
  }

  /** Asks for the run once more. It may begin nothing, so what is said of it
   *  comes from the list that the answer brings. */
  again(run: string): Promise<void> {
    const before = this.runs.find((each) => each.run === run)?.attempt ?? 0;
    return this.change(run, commands.agentRunAgain, () => {
      const now = this.runs.find((each) => each.run === run);
      if (!now) return null;
      if (now.phase === "fetching" || now.phase === "found") return "was_done";
      return now.attempt > before && now.phase !== "ended" ? "asked_again" : null;
    });
  }

  fetchAgain(run: string): Promise<void> {
    return this.change(run, commands.agentRunFetch, () => null);
  }

  letGo(run: string): Promise<void> {
    return this.change(run, commands.agentRunLetGo, () => null);
  }

  private async change(
    run: string,
    call: (run: string) => Promise<RunChanged | null>,
    came: () => Outcome | null,
  ): Promise<void> {
    if (this.busy.has(run)) return;
    this.busy.add(run);
    this.outcomes.delete(run);
    const changed = await call(run).catch(() => null);
    if (changed) this.take(changed.runs);
    const outcome = changed ? (changed.problem ?? came()) : "unknown";
    if (outcome) this.outcomes.set(run, outcome);
    this.busy.delete(run);
    if (!changed) await this.read();
  }

  /** What the run found, for the one view that shows it. */
  async result(run: string): Promise<RunResult | null> {
    return commands.agentRunResult(run).catch(() => null);
  }
}

export const agentRuns = new AgentRuns();
