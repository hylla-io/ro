import { claims, gave } from "$shared/lib/tests/names";
import { describe, expect, it } from "vitest";
import type { AgentComputer, AgentFallback, RoomAgentWork } from "$shared/ipc/bindings";
import {
  keysEndedText,
  keysSuggestionWords,
  laterLine,
  moved,
  nowLine,
  rowText,
  shownRunner,
  shows,
  suggestionWords,
} from "../agent-work-model";

const mac: AgentComputer = {
  id: "mac",
  name: gave("my-mac"),
  kind: "mac",
  state: "this_computer",
  allowed: false,
  first: false,
};
const air: AgentComputer = {
  id: "air",
  name: gave("my-air"),
  kind: "mac",
  state: "off",
  allowed: true,
  first: true,
};
const box: AgentComputer = {
  id: "box",
  name: null,
  kind: "linux",
  state: "not_heard",
  allowed: false,
  first: false,
};

function room(overrides: Partial<RoomAgentWork> = {}): RoomAgentWork {
  return {
    computers: [mac, air, box],
    runner: null,
    fallback: { kind: "usual" },
    now: { kind: "here" },
    suggestion: null,
    failed: false,
    full: false,
    key_set: null,
    keys_ended: null,
    keys_suggestion: null,
    key_sets: [],
    rooms_full: null,
    ...overrides,
  };
}

describe("agent work in words", () => {
  it("reads each computer's row as name, kind and state", () => {
    expect(rowText(mac)).toBe("my-mac, Mac, this computer");
    expect(rowText(air)).toBe("my-air, Mac, off");
    expect(rowText(box)).toBe("Unnamed computer, Linux, not heard from yet");
    expect(rowText({ ...air, kind: null, state: "awake" })).toBe("my-air, awake");
  });

  it("shows only where there is more than one computer", () => {
    expect(shows(undefined)).toBe(false);
    expect(shows([])).toBe(false);
    expect(shows([mac])).toBe(false);
    expect(shows([mac, air])).toBe(true);
  });

  it.each([
    ["no computer named", room(), "Now: my-mac."],
    [
      "the named computer runs it",
      room({ runner: "air", now: { kind: "on", device: "air", passed: [] } }),
      "Now: my-air.",
    ],
    [
      "off, then the next",
      room({
        runner: "air",
        now: { kind: "on", device: "mac", passed: [{ device: "air", why: "off" }] },
      }),
      "my-air is off. Next: my-mac.",
    ],
    [
      "no computer can",
      room({
        runner: "air",
        now: {
          kind: "nobody",
          tried: [
            { device: "air", why: "off" },
            { device: "box", why: "not_allowed" },
          ],
          waits: false,
        },
      }),
      "No computer can run this now: my-air is off; Unnamed computer does not allow it.",
    ],
    [
      "not sent there",
      room({
        runner: "air",
        now: { kind: "on", device: "mac", passed: [{ device: "air", why: "not_sent" }] },
      }),
      "my-air was not chosen on this computer. Next: my-mac.",
    ],
    [
      "every reason in words",
      room({
        now: {
          kind: "nobody",
          tried: [
            { device: "air", why: "not_heard" },
            { device: "box", why: "gone" },
            { device: "mac", why: "missing" },
          ],
          waits: true,
        },
      }),
      "No computer can run this now: my-air has not been heard from yet; Unnamed computer is no longer one of your devices; my-mac lacks what this needs.",
    ],
  ])("says who runs it now: %s", (_case, given, line) => {
    expect(nowLine(given)).toBe(line);
  });

  it("says which computer has no keys for the room's key set, by the set's name", () => {
    const passed = { device: "air", why: "no_keys" as const };
    const sets = [{ id: "s1", name: gave("Work keys"), standing: { kind: "here" as const } }];
    expect(
      nowLine(
        room({
          runner: "air",
          key_set: "s1",
          key_sets: sets,
          now: { kind: "on", device: "mac", passed: [passed] },
        }),
      ),
    ).toBe("my-air has no keys for Work keys. Next: my-mac.");
    expect(
      nowLine(room({ runner: "air", now: { kind: "nobody", tried: [passed], waits: true } })),
    ).toBe("No computer can run this now: my-air has no keys for This computer's keys.");
  });

  it("says plainly what naming another computer does today", () => {
    expect(laterLine(room())).toBeNull();
    expect(laterLine(room({ runner: "mac" }))).toBeNull();
    expect(laterLine(room({ runner: "air" }))).toBe(
      "In Work, you choose for each request whether it runs on my-air or on this computer. A request with files cannot be sent. Run it here.",
    );
    expect(laterLine(room({ runner: "box" }))).toBe(
      "Work cannot be sent to Unnamed computer yet, only to your first computer. Until then, it runs on the computer you start it on.",
    );
    const here = [
      { ...mac, first: true },
      { ...air, first: false },
    ];
    expect(laterLine(room({ computers: here, runner: "air" }))).toBe(
      "This is your first computer. It cannot send work to other computers yet, so work you start here runs here.",
    );
  });

  it("says another computer's suggestion by name, and nothing without one", () => {
    expect(suggestionWords(room())).toBeNull();
    const fallback = { kind: "usual" as const };
    expect(suggestionWords(room({ suggestion: { by: "air", runner: "mac", fallback } }))).toEqual({
      line: "my-air suggests running this room's agent work on my-mac. If my-mac is off, it uses your usual order.",
      label: "Use my-air's suggestion",
    });
    expect(
      suggestionWords(room({ suggestion: { by: "gone", runner: "box", fallback } }))?.line,
    ).toBe(
      "Unnamed computer suggests running this room's agent work on Unnamed computer. If Unnamed computer is off, it uses your usual order.",
    );
  });

  it("says the whole suggestion: every computer its work may go to, each claimed name marked", () => {
    const desk: AgentComputer = { ...box, id: "desk", name: claims("my-mac") };
    const line = (fallback: AgentFallback) =>
      suggestionWords(
        room({ computers: [mac, air, desk], suggestion: { by: "air", runner: "air", fallback } }),
      )?.line;
    const start = "my-air suggests running this room's agent work on my-air.";
    expect(line({ kind: "order", order: ["desk", "mac"] })).toBe(
      `${start} If my-air is off, it tries “my-mac” (calls itself so) and my-mac, in that order.`,
    );
    expect(line({ kind: "none" })).toBe(`${start} If my-air is off, the work waits.`);
    expect(line({ kind: "order", order: [] })).toBe(`${start} If my-air is off, the work waits.`);
  });

  it("says another computer's key set for the room, and nothing without one", () => {
    expect(keysSuggestionWords(room())).toBeNull();
    const keys_suggestion = { by: "air", set: "s1", name: gave("Work keys") };
    expect(keysSuggestionWords(room({ keys_suggestion }))).toEqual({
      line: "my-air suggests the key set Work keys for this room.",
      label: "Use the key set Work keys",
    });
    const theirs = { ...keys_suggestion, name: claims("Work keys") };
    expect(keysSuggestionWords(room({ keys_suggestion: theirs }))?.label).toBe(
      "Use the key set “Work keys” (named on another computer)",
    );
  });

  it("says a name this computer did not give as the computer's own claim", () => {
    const desk: AgentComputer = { ...air, name: claims("Desk") };
    expect(rowText(desk)).toBe("calls itself “Desk”, Mac, off");
    expect(rowText({ ...desk, name: null })).toBe("Unnamed computer, Mac, off");
    const fallback = { kind: "usual" as const };
    expect(
      suggestionWords(
        room({ computers: [mac, desk], suggestion: { by: "air", runner: "air", fallback } }),
      )?.line,
    ).toBe(
      "“Desk” (calls itself so) suggests running this room's agent work on “Desk” (calls itself so). If “Desk” (calls itself so) is off, it uses your usual order.",
    );
  });

  it("says why a room's key set ended and the ways out", () => {
    const set = { id: "s2", name: gave("Home"), standing: { kind: "here" as const } };
    expect(keysEndedText(room())).toBeNull();
    expect(keysEndedText(room({ keys_ended: "removed", key_sets: [set] }))).toBe(
      "This room's key set was removed. The room's agent work waits. Choose another key set, or this computer's keys.",
    );
    expect(keysEndedText(room({ keys_ended: "lost" }))).toBe(
      "This room's key set can no longer be used. The room's agent work waits until you choose this computer's keys.",
    );
    expect(nowLine(room({ keys_ended: "lost", now: { kind: "keys_ended" } }))).toBe(
      "Waiting: this room's key set ended.",
    );
  });

  it("shows this computer as the choice while none is named", () => {
    expect(shownRunner(room())).toBe("mac");
    expect(shownRunner(room({ runner: "air" }))).toBe("air");
  });

  it("moves one place up or down, never past an end", () => {
    expect(moved(["a", "b", "c"], 1, -1)).toEqual(["b", "a", "c"]);
    expect(moved(["a", "b", "c"], 1, 1)).toEqual(["a", "c", "b"]);
    expect(moved(["a", "b", "c"], 0, -1)).toEqual(["a", "b", "c"]);
    expect(moved(["a", "b", "c"], 2, 1)).toEqual(["a", "b", "c"]);
    expect(moved(["a"], 5, 1)).toEqual(["a"]);
  });
});
