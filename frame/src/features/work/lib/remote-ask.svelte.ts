import type { RunReason, RunTarget } from "$shared/ipc/bindings";
import { agentRuns, runnerName, type NotSent, type Place, type Unsent } from "$domain/agent-runs";
import { everyWhileVisible } from "$shared/lib/visible-interval";

/** What stands in the ask bar. */
export type Draft = {
  text: string;
  /** How many files, tabs, notes, cards or workflows go with it. */
  files: number;
  /** A request that runs here is being continued, so this one goes there too. */
  continues: boolean;
};

/** The most a request may be, in bytes: more is told before it is sent. */
const MAX_BYTES = 8192;
const PACE = 5000;

const known = (word: RunReason["word"]): RunReason => ({
  word,
  left_ms: null,
  run: null,
  clock: false,
});

/**
 * Where the next request of one room goes: this computer, or the first one. What
 * is said before it is sent is a help alone; native looks again when it is.
 */
export class RemoteAsk {
  private target = $state.raw<RunTarget | null>(null);
  private epoch = 0;

  readonly space: string;
  private readonly draft: () => Draft;

  constructor(space: string, draft: () => Draft) {
    this.space = space;
    this.draft = draft;
  }

  /** The first computer, when there is a choice to make. */
  readonly first = $derived.by(() => {
    if (this.draft().continues) return null;
    return this.target?.first ?? null;
  });
  readonly name = $derived(runnerName(this.target?.first?.name));
  readonly place = $derived.by(
    (): Place => agentRuns.picks.get(this.space) ?? (this.target?.chosen ? "first" : "here"),
  );
  readonly away = $derived(!!this.first && this.place === "first");
  readonly asking = $derived.by(() => agentRuns.asking.has(this.space));

  /** This very request, when it was tried and did not go. */
  private readonly unsent = $derived.by((): Unsent | null => {
    const unsent = agentRuns.unsent.get(this.space);
    const { text, files } = this.draft();
    return unsent && unsent.text === text.trim() && unsent.files === files ? unsent : null;
  });
  readonly failed = $derived.by((): NotSent | null => this.unsent?.why ?? null);
  /** The run the ask bar itself says was refused. */
  readonly refused = $derived.by(() => (this.away && this.unsent?.run) || null);
  /** Why it would not go as it is. */
  readonly blocked = $derived.by((): RunReason | null => {
    const { text, files } = this.draft();
    if (files > 0) return known("has_files");
    if (new TextEncoder().encode(text.trim()).length > MAX_BYTES) return known("too_long");
    return this.target?.blocked ?? null;
  });
  readonly doubt = $derived(this.target?.doubt ?? null);
  readonly writing = $derived.by(() => !!this.draft().text.trim());
  /** A request being written may be stopped by something that passes. */
  private readonly waits = $derived.by(() => this.away && this.writing);
  readonly picked = $derived.by(() => agentRuns.picks.has(this.space));

  pick(place: Place) {
    agentRuns.picks.set(this.space, place);
    void this.read();
  }

  async read(): Promise<void> {
    const at = ++this.epoch;
    const target = await agentRuns.target(this.space);
    if (target && at === this.epoch) this.target = target;
  }

  /** Looks at once and when the window comes back; and, while something is in the
   *  way of a request being written, every few seconds, so it clears by itself. */
  start(): () => void {
    void this.read();
    const back = () => void this.read();
    window.addEventListener("focus", back);
    const pace = $effect.root(() => {
      $effect(() => {
        if (this.waits) return everyWhileVisible(PACE, () => void this.read());
      });
      // A refusal is of words that stand in the field. Once they were cleared, the same
      // words are a new request. That nobody can tell of a request stays true.
      let wrote = false;
      $effect(() => {
        if (this.writing) wrote = true;
        else if (wrote) {
          const unsent = agentRuns.unsent.get(this.space);
          if (unsent && unsent.why !== "unknown") agentRuns.unsent.delete(this.space);
        }
      });
    });
    return () => {
      ++this.epoch;
      window.removeEventListener("focus", back);
      pace();
    };
  }

  /** Sends the draft; true when it went and its words may leave the field. */
  async send(): Promise<boolean> {
    const { text, files } = this.draft();
    const run = await agentRuns.ask(this.space, text.trim(), files);
    void this.read();
    return run !== null;
  }
}
