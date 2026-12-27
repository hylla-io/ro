import type { AgentRun } from "$shared/ipc/bindings";

/** Where a run stands, as one word to compare: a minute that passed is no change. */
export const standing = (run: AgentRun): string =>
  `${run.attempt}:${run.phase}:${run.reason?.word ?? ""}`;

/** What a listener should hear of the runs: only a change of phase or reason,
 *  never a minute that passed, and nothing of what was there at first. */
export class RunNews {
  private known: Map<string, string> | null = null;

  /** The runs that are new or changed since the last call. */
  next(runs: readonly AgentRun[]): AgentRun[] {
    const before = this.known;
    this.known = new Map(runs.map((run) => [run.run, standing(run)]));
    if (!before) return [];
    return runs.filter((run) => before.get(run.run) !== this.known!.get(run.run));
  }
}
