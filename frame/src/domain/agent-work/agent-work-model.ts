import * as m from "$shared/i18n/messages";
import type {
  AgentComputer,
  AgentComputerState,
  AgentFallback,
  AgentPassed,
  RoomAgentWork,
} from "$shared/ipc/bindings";
import { deviceName, deviceTitle, setName } from "$shared/lib/shown-name";

/** A computer's name inside a sentence, or a plain word while it has not said
 *  one. */
export function computerName(computer: AgentComputer | undefined): string {
  return deviceName(computer?.name, m.agent_work_unnamed());
}

const KINDS: Record<string, string> = { mac: "Mac", windows: "Windows", linux: "Linux" };

/** "Mac", "Windows", "Linux": product names, the same in every language. */
export function kindWord(kind: string | null): string | null {
  return kind ? (KINDS[kind] ?? null) : null;
}

const STATES: Record<AgentComputerState, () => string> = {
  this_computer: m.agent_work_state_this,
  awake: m.agent_work_state_awake,
  off: m.agent_work_state_off,
  not_heard: m.agent_work_state_not_heard,
};

/** How a computer stands, in words. */
export function stateWord(state: AgentComputerState): string {
  return STATES[state]();
}

/** A computer's name as its row says it: a name this computer did not give is
 *  the computer's own claim. */
export function rowName(computer: AgentComputer): string {
  return deviceTitle(computer.name, m.agent_work_unnamed());
}

/** A computer's row in words, as a radio or list row reads: "my-mac, Mac, awake". */
export function rowText(computer: AgentComputer): string {
  return [rowName(computer), kindWord(computer.kind), stateWord(computer.state)]
    .filter(Boolean)
    .join(", ");
}

/** Agent work is shown only where there is more than one computer. */
export function shows(computers: readonly AgentComputer[] | undefined): boolean {
  return (computers?.length ?? 0) > 1;
}

/** This computer, as the list names it. */
function thisComputer(computers: readonly AgentComputer[]): AgentComputer | undefined {
  return computers.find((computer) => computer.state === "this_computer");
}

/** The computer the room's choice shows: the one named, else this one, where a
 *  room named for no computer runs its work when started here. */
export function shownRunner(room: RoomAgentWork): string | undefined {
  return room.runner ?? thisComputer(room.computers)?.id;
}

const named = (room: RoomAgentWork, id: string) =>
  computerName(room.computers.find((computer) => computer.id === id));

function reason(room: RoomAgentWork, passed: AgentPassed): string {
  const name = named(room, passed.device);
  switch (passed.why) {
    case "off":
      return m.agent_work_why_off({ name });
    case "not_heard":
      return m.agent_work_why_not_heard({ name });
    case "not_allowed":
      return m.agent_work_why_not_allowed({ name });
    case "not_sent":
      return m.agent_work_why_not_sent({ name });
    case "gone":
      return m.agent_work_why_gone({ name });
    case "missing":
      return m.agent_work_why_missing({ name });
    case "no_keys":
      return m.agent_work_why_no_keys({ name, set: keySetName(room) });
  }
}

/** The name of the room's key set; this computer's keys when it names none. */
function keySetName(room: RoomAgentWork): string {
  const set = room.key_sets.find((each) => each.id === room.key_set);
  return set ? setName(set.name) : m.agent_work_keys_this();
}

const reasons = (room: RoomAgentWork, passed: AgentPassed[]) =>
  passed.map((each) => reason(room, each)).join("; ");

/** One line on who runs the room's agent work now, and why not the others:
 *  "Now: my-mac.", "my-mac is off. Next: my-air.", "No computer can run this
 *  now: my-mac is off; my-air does not allow it." */
export function nowLine(room: RoomAgentWork): string {
  const now = room.now;
  switch (now.kind) {
    case "here":
      return m.agent_work_now({ name: computerName(thisComputer(room.computers)) });
    case "on":
      return now.passed.length === 0
        ? m.agent_work_now({ name: named(room, now.device) })
        : m.agent_work_next({ reasons: reasons(room, now.passed), name: named(room, now.device) });
    case "nobody":
      return m.agent_work_nobody({ reasons: reasons(room, now.tried) });
    case "keys_ended":
      return m.agent_work_now_keys_ended();
  }
}

/** Why the room's key set ended and the ways out, in words; null while it
 *  uses one that counts, or this computer's keys. */
export function keysEndedText(room: Pick<RoomAgentWork, "keys_ended" | "key_sets">): string | null {
  if (!room.keys_ended) return null;
  const why = {
    removed: m.agent_work_keys_ended_removed,
    with_maker: m.agent_work_keys_ended_maker,
    lost: m.agent_work_keys_ended_lost,
  }[room.keys_ended]();
  const out = room.key_sets.length
    ? m.agent_work_keys_ended_choose()
    : m.agent_work_keys_ended_choose_this();
  return `${why} ${out}`;
}

/** Another computer's choice for the room, whole, with the name of its
 *  button: "my-air suggests running this room's agent work on my-mini. If
 *  my-mini is off, the work waits." Taking it lets the room's work go to
 *  each computer it names, so each is named. Null when there is none. */
export function suggestionWords(room: RoomAgentWork): { line: string; label: string } | null {
  const suggestion = room.suggestion;
  if (!suggestion) return null;
  const by = named(room, suggestion.by);
  const runner = named(room, suggestion.runner);
  return {
    line: `${m.agent_work_suggestion({ by, runner })} ${fallbackWords(room, runner, suggestion.fallback)}`,
    label: m.agent_work_use_suggestion_label({ by }),
  };
}

/** Where a suggested room's work goes when its computer is off. */
function fallbackWords(room: RoomAgentWork, runner: string, fallback: AgentFallback): string {
  switch (fallback.kind) {
    case "usual":
      return m.agent_work_suggestion_usual({ runner });
    case "none":
      return m.agent_work_suggestion_none({ runner });
    case "order": {
      if (fallback.order.length === 0) return m.agent_work_suggestion_none({ runner });
      const names = fallback.order.map((id) => named(room, id));
      const list = new Intl.ListFormat(undefined, { type: "conjunction" }).format(names);
      return m.agent_work_suggestion_order({ runner, names: list });
    }
  }
}

/** Another computer's key set for the room, in words, with the name of its
 *  button; null when there is none. It changes nothing until taken. */
export function keysSuggestionWords(room: RoomAgentWork): { line: string; label: string } | null {
  const suggestion = room.keys_suggestion;
  if (!suggestion) return null;
  const set = setName(suggestion.name);
  return {
    line: m.agent_work_keys_suggestion({ by: named(room, suggestion.by), set }),
    label: m.agent_work_keys_suggestion_label({ set }),
  };
}

/** Where the room names another computer, say plainly what that does today: work
 *  goes to the first computer alone, when a person sends it there. */
export function laterLine(room: RoomAgentWork): string | null {
  const here = thisComputer(room.computers);
  if (!room.runner || room.runner === here?.id) return null;
  if (here?.first) return m.agent_work_later_from_first();
  const name = named(room, room.runner);
  const first = room.computers.some((computer) => computer.id === room.runner && computer.first);
  return first ? m.agent_work_later({ name }) : m.agent_work_later_not_first({ name });
}

/** `list` with the entry at `index` moved one place up (-1) or down (1). */
export function moved<T>(list: readonly T[], index: number, by: -1 | 1): T[] {
  const next = [...list];
  const to = index + by;
  if (index < 0 || index >= next.length || to < 0 || to >= next.length) return next;
  [next[index], next[to]] = [next[to]!, next[index]!];
  return next;
}
