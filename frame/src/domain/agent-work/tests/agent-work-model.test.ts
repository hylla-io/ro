import { describe, expect, it } from "vitest";
import type { AgentComputer, RoomAgentWork } from "$shared/ipc/bindings";
import { laterLine, moved, nowLine, rowText, shownRunner, shows } from "../agent-work-model";

const mac: AgentComputer = {
  id: "mac",
  name: "my-mac",
  kind: "mac",
  state: "this_computer",
  allowed: false,
};
const air: AgentComputer = { id: "air", name: "my-air", kind: "mac", state: "off", allowed: true };
const box: AgentComputer = {
  id: "box",
  name: null,
  kind: "linux",
  state: "not_heard",
  allowed: false,
};

function room(overrides: Partial<RoomAgentWork> = {}): RoomAgentWork {
  return {
    computers: [mac, air, box],
    runner: null,
    fallback: { kind: "usual" },
    now: { kind: "here" },
    failed: false,
    key_set: null,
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
    const sets = [{ id: "s1", name: "Work keys", standing: { kind: "here" as const } }];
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

  it("says plainly that work runs here for now when another computer is named", () => {
    expect(laterLine(room())).toBeNull();
    expect(laterLine(room({ runner: "mac" }))).toBeNull();
    expect(laterLine(room({ runner: "air" }))).toBe(
      "For now, agent work runs on the computer you start it on. Running it on my-air comes in a later version.",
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
