import type { AgentRun, RunReason, RunWord } from "$shared/ipc/bindings";
import { gave } from "./names";

export const reason = (word: RunWord, more: Partial<RunReason> = {}): RunReason => ({
  word,
  left_ms: null,
  run: null,
  clock: false,
  ...more,
});

/** A run that works on my-mac, for the room Work. */
export const aRun = (more: Partial<AgentRun> = {}): AgentRun => ({
  run: "r1",
  name: gave("my-mac"),
  room: "Work",
  attempt: 1,
  phase: "working",
  reason: null,
  again: { kind: "after", ms: 1_500_000 },
  can_stop: true,
  may_let_go: false,
  cost: { kind: "set_aside", micro_usd: 500_000 },
  asked_at: Date.UTC(2026, 11, 20, 9, 30),
  goes_at: null,
  there_until: null,
  ...more,
});

export const ended = (word: RunWord, more: Partial<AgentRun> = {}): AgentRun =>
  aRun({
    phase: "ended",
    reason: reason(word),
    again: { kind: "now" },
    can_stop: false,
    may_let_go: true,
    cost: { kind: "counted", micro_usd: 12_000 },
    goes_at: Date.UTC(2026, 11, 27, 9, 30),
    ...more,
  });

export const found = (more: Partial<AgentRun> = {}): AgentRun =>
  aRun({
    phase: "found",
    again: { kind: "never", word: "text_gone" },
    can_stop: false,
    may_let_go: true,
    cost: { kind: "counted", micro_usd: 42_000 },
    goes_at: Date.UTC(2026, 11, 27, 9, 30),
    ...more,
  });
