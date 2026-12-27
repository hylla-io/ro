/**
 * Work sent to the first computer, on the native side, for the tutorial stage: my-laptop asks, my-mac does it. Each
 * answer is the Rust core's for this one story (desktop/src/sync_runs/screen.rs and for_others.rs, sync_agent_work.rs):
 * my-mac lets my-laptop start work, the room Work sends its work there, one request goes, is worked on, is done, and is
 * let go. The two Macs tell each other over the stage's bus, as they would over Tailscale; the stage says when my-mac
 * begins and when it is done (window.__work.step), so no sentence waits for a clock. Made-up names only. Runs in the
 * browser.
 */
import type {
  AgentFallback,
  AgentRun,
  AgentWorkStatus,
  NoteReply,
  ResourceReply,
  RoomAgentWork,
  RunAsked,
  RunChanged,
  RunResult,
  RunTarget,
  ShownName,
  WorkCallV1,
  WorkForOthers,
  WorkResponseV1,
} from "../../frame/src/shared/ipc/bindings.ts";
import { FOUND, listen, NAMES, send } from "./bus.ts";
import { agentComputers, isFirstOfGroup } from "./mac-group.ts";

const ROOM = "room-work";
const DAY = 24 * 60 * 60 * 1000;
const COST = 42_000;
const ASIDE = 500_000;
/** Another device's name is its claim on every computer but the first (household.rs, vouched). */
const firstName: ShownName = { raw: NAMES.mac, vouched: false };

type Phase = "no_word_yet" | "working" | "found";
/** my-mac lets my-laptop start work there. */
let allowed = false;
/** What my-laptop chose for the room Work; null: this computer. */
let runner: string | null = null;
let fallback: AgentFallback = { kind: "usual" };
let run: { phase: Phase; readonly at: number } | null = null;
let letGo = false;

listen((message) => {
  if (message.kind === "may-start") allowed = message.on;
  if (message.kind === "run") {
    run = { phase: message.phase, at: message.at };
    // As the window's next look at the list would find it.
    window.dispatchEvent(new Event("focus"));
  }
});

const computers = () => agentComputers().map((each) => (each.state === "this_computer" ? each : { ...each, allowed: isFirstOfGroup() && allowed }));

export const agentWorkStatus = async (): Promise<AgentWorkStatus> => ({ computers: computers(), failed: false, full: false });

export async function agentWorkSetAllowed(_device: string, on: boolean): Promise<AgentWorkStatus> {
  allowed = on;
  send({ kind: "may-start", on });
  return agentWorkStatus();
}

function nowOf(on: string | null): RoomAgentWork["now"] {
  if (on === null) return { kind: "here" };
  return allowed ? { kind: "on", device: on, passed: [] } : { kind: "nobody", tried: [{ device: on, why: "not_allowed" }], waits: true };
}

export async function roomAgentWork(space: string): Promise<RoomAgentWork> {
  const on = space === ROOM ? runner : null;
  return { computers: computers(), runner: on, fallback, now: nowOf(on), suggestion: null, failed: false, full: false, key_set: null, keys_ended: null, keys_suggestion: null, key_sets: [], rooms_full: null };
}

export async function roomAgentWorkSet(space: string, next: string, then: AgentFallback): Promise<RoomAgentWork> {
  if (space === ROOM) [runner, fallback] = [agentComputers().find((each) => each.id === next)?.state === "this_computer" ? null : next, then];
  return roomAgentWork(space);
}

// ---- my-laptop asks ----

function runs(): AgentRun[] {
  if (run === null || letGo) return [];
  const done = run.phase === "found";
  return [
    {
      run: "run-1",
      name: firstName,
      room: "Work",
      attempt: 1,
      phase: run.phase,
      reason: null,
      again: done ? { kind: "never", word: "text_gone" } : { kind: "after", ms: 25 * 60 * 1000 },
      can_stop: !done,
      may_let_go: done,
      cost: run.phase === "no_word_yet" ? { kind: "unknown" } : done ? { kind: "counted", micro_usd: COST } : { kind: "set_aside", micro_usd: ASIDE },
      asked_at: run.at,
      goes_at: done ? run.at + 7 * DAY : null,
      there_until: null,
    },
  ];
}

export async function agentRunsTarget(space: string): Promise<RunTarget> {
  const first = computers().find((each) => each.first && each.state !== "this_computer") ?? null;
  if (first === null) return { first: null, chosen: false, blocked: null, doubt: null };
  const chosen = space === ROOM && runner === first.id;
  return { first, chosen, blocked: chosen ? null : { word: "not_chosen", left_ms: null, run: null, clock: false }, doubt: allowed ? null : "not_allowed" };
}

export async function agentRunAsk(): Promise<RunAsked> {
  run = { phase: "no_word_yet", at: Date.now() };
  send({ kind: "run", phase: run.phase, at: run.at });
  return { run: "run-1", problem: null, runs: runs() };
}

export const agentRuns = async (): Promise<AgentRun[]> => runs();

export const agentRunResult = async (): Promise<RunResult> => ({ text: run?.phase === "found" ? FOUND : null, problem: null });

export async function agentRunLetGo(): Promise<RunChanged> {
  letGo = true;
  return { problem: null, runs: runs() };
}

// ---- my-mac does it ----

export async function agentRunsForOthers(): Promise<WorkForOthers> {
  if (!isFirstOfGroup()) return { shows: false, known: false, state: "taking", computers: [] };
  const working = run?.phase === "working";
  const done = run?.phase === "found";
  const asker = agentComputers().find((each) => each.state !== "this_computer");
  if (asker === undefined || (!allowed && run === null)) return { shows: true, known: true, state: "taking", computers: [] };
  return {
    shows: true,
    known: true,
    state: "taking",
    computers: [
      {
        id: asker.id,
        name: asker.name,
        belongs: true,
        allowed,
        spent: done ? COST : 0,
        set_aside: working ? ASIDE : 0,
        limit: 3_000_000,
        starts: working || done ? 1 : 0,
        max_starts: 20,
        runs: run !== null && (working || done) ? [{ asked_at: run.at, state: done ? "done" : "running", cost: done ? { kind: "counted", micro_usd: COST } : { kind: "set_aside", micro_usd: ASIDE } }] : [],
      },
    ],
  };
}

/** my-mac says that it works on the request, or that it is done: both Macs hear it. */
export function step(phase: "working" | "found"): void {
  const at = run?.at ?? Date.now();
  run = { phase, at };
  send({ kind: "run", phase, at });
  window.dispatchEvent(new Event("focus"));
}

// ---- The words in Work's ask bar, which native keeps ----

/** No note and no task yet. */
export const noteCall = async (profile: string): Promise<NoteReply> => ({ profile, response: { kind: "page", items: [], next: null } });

export async function resourceCall(profile: string, call: { readonly kind: string }): Promise<ResourceReply> {
  const counts = { inbox: 0, today: 0, overdue: 0, upcoming: 0, all: 0, completed: 0, trash: 0 };
  if (call.kind === "task_overview") return { profile, response: { kind: "task_overview", lists: [], counts } } as unknown as ResourceReply;
  if (call.kind === "task_page") return { profile, response: { kind: "task_page", lists: [], metadata: [], items: [], next: null, counts } } as unknown as ResourceReply;
  if (call.kind === "get") return { profile, response: { kind: "error", error: "not_found" } } as unknown as ResourceReply;
  return { profile, response: { kind: "page", items: [], next: null } };
}

let draft = { text: "", revision: 1 };
export async function workCall(profile: string, call: WorkCallV1): Promise<WorkResponseV1> {
  const answer = (reply: unknown) => ({ version: 1, profile, reply }) as WorkResponseV1;
  if (call.kind !== "environment" || (call.request.kind !== "composer_read" && call.request.kind !== "composer_save")) return answer({ kind: "error", error: "not_found" });
  const request = call.request;
  if (request.kind === "composer_save") {
    if (request.expected !== String(draft.revision)) return answer({ kind: "error", error: "conflict" });
    draft = { text: request.text, revision: draft.revision + 1 };
  }
  return answer({ kind: "environment", reply: { kind: "composer", draft: { profile, space: request.space, text: draft.text, revision: String(draft.revision) } } });
}
