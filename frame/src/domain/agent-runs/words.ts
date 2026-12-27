import * as m from "$shared/i18n/messages";
import type { AgentRun, RunDoubt, RunReason, RunWord, ShownName } from "$shared/ipc/bindings";
import { formatLocale } from "$shared/lib/format-locale";
import { deviceName } from "$shared/lib/shown-name";
import type { NotSent, Outcome } from "./runs.svelte";

/*
 * Every sentence about work sent to the first computer. Each reason has its own;
 * a new one does not compile until it has words here.
 */

/** What a person can do about a reason, beside trying again from the list. The
 *  list has no words to run here, so "here" is for the ask bar alone. */
export type Fix = "here" | "settings" | "room" | "retry" | "show";

type Named = (inputs: { name: string }) => string;
type Words = {
  /** What it says of the work: nothing was sent, it was not started, … */
  kind: "not_sent" | "refused" | "stopped" | "failed" | "later";
  say: Named;
  fixes?: readonly Fix[];
};

const WORDS: Record<RunWord, Words> = {
  has_files: { kind: "not_sent", say: m.agent_run_has_files, fixes: ["here"] },
  too_long: { kind: "not_sent", say: m.agent_run_too_long },
  sync_off: { kind: "not_sent", say: m.agent_run_sync_off, fixes: ["settings", "here"] },
  no_room: { kind: "not_sent", say: m.agent_run_no_room },
  room_keys: { kind: "not_sent", say: m.agent_run_room_keys, fixes: ["room", "here"] },
  keys_ended: { kind: "not_sent", say: m.agent_run_keys_ended, fixes: ["room"] },
  not_first: { kind: "not_sent", say: m.agent_run_not_first, fixes: ["here"] },
  not_linked: { kind: "not_sent", say: m.agent_run_not_linked, fixes: ["settings", "here"] },
  not_chosen: { kind: "not_sent", say: m.agent_run_not_chosen, fixes: ["room", "here"] },
  unreachable: { kind: "not_sent", say: m.agent_run_unreachable, fixes: ["retry", "here"] },
  removed: { kind: "not_sent", say: m.agent_run_removed, fixes: ["settings", "here"] },
  not_synced: { kind: "not_sent", say: m.agent_run_not_synced, fixes: ["retry", "here"] },
  their_sync_off: { kind: "not_sent", say: m.agent_run_their_sync_off, fixes: ["here"] },
  clock: { kind: "not_sent", say: m.agent_run_clock, fixes: ["retry", "here"] },
  outdated: { kind: "not_sent", say: m.agent_run_outdated, fixes: ["here"] },
  no_token: { kind: "not_sent", say: m.agent_run_no_token, fixes: ["retry", "here"] },
  still_asked: { kind: "later", say: m.agent_run_still_asked, fixes: ["show"] },
  not_open: { kind: "not_sent", say: m.agent_run_not_open, fixes: ["here"] },
  not_saved: { kind: "not_sent", say: m.agent_run_not_saved, fixes: ["retry", "here"] },
  refused_not_allowed: { kind: "refused", say: m.agent_run_refused_not_allowed, fixes: ["here"] },
  refused_not_sent: {
    kind: "refused",
    say: m.agent_run_refused_not_sent,
    fixes: ["room", "retry", "here"],
  },
  refused_keys_ended: { kind: "refused", say: m.agent_run_refused_keys_ended, fixes: ["room"] },
  refused_keys_not_here: {
    kind: "refused",
    say: m.agent_run_refused_keys_not_here,
    fixes: ["room", "here"],
  },
  refused_cap_reached: { kind: "refused", say: m.agent_run_refused_cap_reached, fixes: ["here"] },
  refused_busy: { kind: "refused", say: m.agent_run_refused_busy, fixes: ["retry", "here"] },
  refused_off: { kind: "refused", say: m.agent_run_refused_off, fixes: ["here"] },
  refused_no_model: { kind: "refused", say: m.agent_run_refused_no_model, fixes: ["here"] },
  refused_proxy: { kind: "refused", say: m.agent_run_refused_proxy, fixes: ["here"] },
  refused_no_clock: { kind: "refused", say: m.agent_run_refused_no_clock, fixes: ["here"] },
  refused_too_large: { kind: "refused", say: m.agent_run_refused_too_large, fixes: ["here"] },
  refused_stale: { kind: "refused", say: m.agent_run_refused_stale, fixes: ["retry", "here"] },
  refused_bad_request: { kind: "refused", say: m.agent_run_refused_bad_request, fixes: ["here"] },
  stopped_cancelled: { kind: "stopped", say: m.agent_run_stopped_cancelled },
  stopped_slept: { kind: "stopped", say: m.agent_run_stopped_slept },
  stopped_alone: { kind: "stopped", say: m.agent_run_stopped_alone },
  stopped_out_of_time: { kind: "stopped", say: m.agent_run_stopped_out_of_time },
  stopped_spent: { kind: "stopped", say: m.agent_run_stopped_spent },
  stopped_not_allowed: { kind: "stopped", say: m.agent_run_stopped_not_allowed },
  stopped_not_sent: { kind: "stopped", say: m.agent_run_stopped_not_sent, fixes: ["room"] },
  stopped_restarted: { kind: "stopped", say: m.agent_run_stopped_restarted },
  stopped_off: { kind: "stopped", say: m.agent_run_stopped_off },
  stopped_keys_ended: { kind: "stopped", say: m.agent_run_stopped_keys_ended, fixes: ["room"] },
  failed_model: { kind: "failed", say: m.agent_run_failed_model },
  failed_not_finished: { kind: "failed", say: m.agent_run_failed_not_finished },
  failed_could_not_run: { kind: "failed", say: m.agent_run_failed_could_not_run },
  failed_kind_unknown: { kind: "failed", say: m.agent_run_failed_kind_unknown },
  failed_too_long: { kind: "failed", say: m.agent_run_failed_too_long },
  failed_not_ready: { kind: "failed", say: m.agent_run_failed_not_ready },
  failed_internal: { kind: "failed", say: m.agent_run_failed_internal },
  failed_result_too_long: { kind: "failed", say: m.agent_run_failed_result_too_long },
  failed_other: { kind: "failed", say: m.agent_run_failed_other },
  no_word: { kind: "later", say: m.agent_run_no_word },
  again_no_word: { kind: "later", say: m.agent_run_again_no_word },
  may_still_run: { kind: "later", say: m.agent_run_may_still_run },
  not_known: { kind: "later", say: m.agent_run_not_known },
  not_listed: { kind: "later", say: m.agent_run_not_listed },
  text_gone: { kind: "later", say: m.agent_run_text_gone },
  was_stopped: { kind: "later", say: m.agent_run_was_stopped },
  result_gone: { kind: "later", say: m.agent_run_result_gone },
  result_damaged: { kind: "later", say: m.agent_run_result_damaged },
};

/** The computer's name inside a sentence. */
export const runnerName = (name: ShownName | null | undefined): string =>
  deviceName(name, m.agent_work_unnamed());

const sentences = (...parts: (string | false | null | undefined)[]) =>
  parts.filter(Boolean).join(" ");

const hint = (reason: RunReason) => reason.clock && m.agent_run_clock_hint();

/** The other computer refused the run, so nothing of this try began. */
export const wasRefused = (run: AgentRun): boolean =>
  !!run.reason && WORDS[run.reason.word].kind === "refused";

/** Why a request did not go, or, before it is sent (`before`), would not. */
export function notSentText(reason: NotSent, name: string, before = false): string {
  if (reason === "unknown") return m.agent_run_outcome_unknown();
  const { kind, say } = WORDS[reason.word];
  const lead =
    !before &&
    ((kind === "not_sent" && m.agent_run_not_sent_lead()) ||
      (kind === "refused" && m.agent_run_refused_lead({ name })));
  return sentences(lead, say({ name }), hint(reason));
}

export const fixesOf = (reason: NotSent): readonly Fix[] =>
  reason === "unknown" ? [] : (WORDS[reason.word].fixes ?? []);

/** How a run ended, whole. */
function endedText(run: AgentRun, reason: RunReason, name: string): string {
  const { kind, say } = WORDS[reason.word];
  const first = run.attempt <= 1;
  const lead = {
    not_sent: () => (first ? m.agent_run_not_sent_lead() : m.agent_run_nothing_new()),
    refused: () =>
      first ? m.agent_run_refused_lead({ name }) : m.agent_run_refused_again({ name }),
    stopped: m.agent_run_stopped_lead,
    failed: m.agent_run_failed_lead,
    later: () => "",
  }[kind]();
  // Only where there is a Try again is it spoken of.
  const way =
    reason.word === "no_word" &&
    (run.again.kind === "never"
      ? m.agent_run_no_word_let_go()
      : m.agent_run_no_word_again({ name }));
  return sentences(lead, say({ name }), way, hint(reason));
}

/** Where a run stands, whole. It names no time that runs, so it changes only when
 *  the run does. */
export function runText(run: AgentRun): string {
  const name = runnerName(run.name);
  switch (run.phase) {
    case "no_word_yet":
      return m.agent_run_no_word_yet({ name });
    case "working":
      return m.agent_run_working({ name });
    case "stopping":
      return m.agent_run_stopping({ name });
    case "fetching":
      return m.agent_run_fetching({ name });
    case "found":
      return m.agent_run_found();
    case "ended":
      return run.reason ? endedText(run, run.reason, name) : m.agent_run_failed_lead();
  }
}

const SHORT: Record<AgentRun["phase"], () => string> = {
  no_word_yet: m.agent_run_short_sent,
  working: m.agent_run_short_working,
  stopping: m.agent_run_short_stopping,
  fetching: m.agent_run_short_fetching,
  found: m.agent_run_short_found,
  ended: m.agent_run_short_ended,
};

/** How it ended, in a word or two; `SHORT` where that is not known or never went. */
const SHORT_END: Partial<Record<Words["kind"], () => string>> = {
  refused: m.agent_run_short_refused,
  stopped: m.agent_run_short_stopped,
  failed: m.agent_run_short_failed,
};

/** Where a run stands, in a word or two. */
const shortText = (run: AgentRun): string =>
  ((run.reason && SHORT_END[WORDS[run.reason.word].kind]) ?? SHORT[run.phase])();

/** "On my-mac: working", cut round the state: a long name may be cut short, the
 *  state may not. A language may put either first. */
export function placeParts(run: AgentRun): { before: string; state: string; after: string } {
  const [before = "", after = ""] = m
    .agent_run_button({ name: runnerName(run.name), state: "\u0000" })
    .split("\u0000");
  return { before, state: shortText(run), after };
}

/** "On my-mac: working". */
export function placeText(run: AgentRun): string {
  const { before, state, after } = placeParts(run);
  return before + state + after;
}

/** What the last thing done to a run came to. */
export function outcomeText(outcome: Outcome, run: AgentRun): string {
  const name = runnerName(run.name);
  if (outcome === "unknown") return m.agent_run_outcome_unknown();
  if (outcome === "asked_again") return m.agent_run_again_new({ name });
  if (outcome === "was_done") return m.agent_run_again_done();
  const { kind, say } = WORDS[outcome.word];
  // Something of this run may have run before: only the new try cost nothing.
  const lead = kind === "not_sent" && m.agent_run_nothing_new();
  return sentences(lead, say({ name }), hint(outcome));
}

/** The one line that says a person must know something before going on: it may
 *  still run, or its result is damaged. */
export const needsCare = (run: AgentRun): boolean =>
  run.reason?.word === "result_damaged" || run.phase === "stopping";

const DOUBTS: Record<RunDoubt, Named> = {
  away: m.agent_run_doubt_away,
  not_allowed: m.agent_run_doubt_not_allowed,
  not_taking: m.agent_run_doubt_not_taking,
};
export const doubtText = (doubt: RunDoubt, name: string): string => DOUBTS[doubt]({ name });

/** How much longer the run may go on at most: whole minutes, never too few. */
export function leftText(run: AgentRun): string | null {
  const left = run.again.kind === "after" ? run.again.ms : null;
  if (left === null) return null;
  const time = new Intl.NumberFormat(formatLocale(), {
    style: "unit",
    unit: "minute",
    unitDisplay: "long",
  }).format(Math.max(1, Math.ceil(left / 60_000)));
  return m.agent_run_at_most({ time });
}

export const dayText = (at: number): string =>
  new Intl.DateTimeFormat(formatLocale(), { dateStyle: "long" }).format(at);
