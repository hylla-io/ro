import { describe, expect, it } from "vitest";
import type { KeySetView } from "$shared/ipc/bindings";
import {
  faultText,
  inputs,
  onlyText,
  removedWords,
  roomsText,
  serverChangedText,
  standingText,
  withChange,
  withProvider,
  withoutProvider,
} from "../key-sets-model";

function set(overrides: Partial<KeySetView> = {}): KeySetView {
  return {
    id: "s1",
    name: "Work keys",
    providers: [
      {
        provider: "open_ai",
        endpoint: null,
        models: ["gpt-x", "gpt-y"],
        key_here: true,
        server_changed: false,
        needs_yes: false,
        server_now: null,
      },
      {
        provider: "compatible",
        endpoint: "http://localhost:11434/v1",
        models: [],
        key_here: false,
        server_changed: false,
        needs_yes: false,
        server_now: null,
      },
    ],
    standing: { kind: "here" },
    only_on: null,
    only_here: false,
    rooms: [],
    removable: true,
    ...overrides,
  };
}

describe("key sets in words", () => {
  it("says where a set's keys are", () => {
    const cases: [KeySetView["standing"], string][] = [
      [{ kind: "here" }, "Keys are on this computer."],
      [{ kind: "nobody" }, "No computer has keys for this set."],
      [{ kind: "on", names: ["my-studio"] }, "Keys are on my-studio only."],
      [{ kind: "on", names: ["my-studio", "my-air"] }, "Keys are on my-studio and my-air."],
      [{ kind: "on", names: [] }, "No computer has keys for this set."],
    ];
    for (const [standing, line] of cases) expect(standingText(standing)).toBe(line);
  });

  it("says when a set works on one computer only", () => {
    expect(onlyText(set())).toBeNull();
    expect(onlyText(set({ only_on: "my-mac", only_here: true }))).toBe(
      "It uses a server on this computer, so only this computer can use it.",
    );
    expect(onlyText(set({ only_on: "my-studio" }))).toBe(
      "It uses a server on my-studio, so only my-studio can use it. Change its providers on my-studio.",
    );
  });

  it("says when the server a key was typed for changed", () => {
    const provider = set().providers[1]!;
    expect(serverChangedText(set(), provider)).toBeNull();
    expect(serverChangedText(set(), { server_changed: true, server_now: "example.ts.net" })).toBe(
      "The server for Work keys changed to example.ts.net. Enter the key again to use it.",
    );
    expect(serverChangedText(set(), { server_changed: true, server_now: null })).toBe(
      "The server for Work keys changed. Enter the key again to use it.",
    );
  });

  it("names the rooms it knows and counts the rest", () => {
    const names = new Map([
      ["r1", "Work"],
      ["r2", "Study"],
    ]);
    expect(roomsText(["r1"], names)).toBe("Work");
    expect(roomsText(["r1", "r2"], names)).toBe("Work and Study");
    expect(roomsText(["r1", "elsewhere"], names)).toBe("Work and 1 more");
  });

  it("changes one provider and keeps the rest as they were", () => {
    expect(inputs(set())).toEqual([
      { provider: "open_ai", endpoint: null, models: ["gpt-x", "gpt-y"] },
      { provider: "compatible", endpoint: "http://localhost:11434/v1", models: [] },
    ]);
    expect(withProvider(set(), "anthropic").map((each) => each.provider)).toEqual([
      "open_ai",
      "compatible",
      "anthropic",
    ]);
    expect(withProvider(set(), "open_ai")).toHaveLength(2);
    expect(withoutProvider(set(), "open_ai").map((each) => each.provider)).toEqual(["compatible"]);
    expect(withChange(set(), "open_ai", "  ", " gpt-z ")[0]).toEqual({
      provider: "open_ai",
      endpoint: null,
      models: ["gpt-z", "gpt-y"],
    });
    expect(withChange(set(), "open_ai", "", "")[0]!.models).toEqual(["gpt-y"]);
    expect(withChange(set(), "compatible", " http://127.0.0.1:1234/v1 ", "llama")[1]).toEqual({
      provider: "compatible",
      endpoint: "http://127.0.0.1:1234/v1",
      models: ["llama"],
    });
  });

  it("says why a change was not kept", () => {
    expect(faultText("taken")).toBe("Another key set has that name.");
    expect(faultText("not_here")).toBe(
      "This key set uses a server on another computer. Change it there.",
    );
    expect(faultText("vault")).toBe("The OS credential store didn’t allow this change.");
    expect(faultText("not_yours")).toBe(
      "Only the computer that made this set, or your first computer, can remove it.",
    );
    expect(faultText("full")).toBe(
      "This computer keeps as many key set changes as it may. The change was not saved.",
    );
  });

  it.each([
    [
      { id: "s1", name: "Old keys", by: "my-air", with_maker: false },
      "Old keys",
      'The key set "Old keys" was removed on my-air. Its keys are still stored here.',
      'Delete the keys of "Old keys" from this computer',
    ],
    [
      { id: "s1", name: "Old keys", by: null, with_maker: false },
      "Old keys",
      'The key set "Old keys" was removed on another computer. Its keys are still stored here.',
      'Delete the keys of "Old keys" from this computer',
    ],
    [
      { id: "s1", name: null, by: "my-air", with_maker: false },
      "A key set",
      "A key set was removed on my-air. Its keys are still stored here.",
      "Delete the keys of a removed key set from this computer",
    ],
    [
      { id: "s1", name: "Old keys", by: null, with_maker: true },
      "Old keys",
      'The computer that made the key set "Old keys" is no longer in your group, so the set ended. Its keys are still stored here.',
      'Delete the keys of "Old keys" from this computer',
    ],
    [
      { id: "s1", name: null, by: null, with_maker: true },
      "A key set",
      "The computer that made this key set is no longer in your group, so the set ended. Its keys are still stored here.",
      "Delete the keys of a removed key set from this computer",
    ],
    [
      { id: "s1", name: null, by: null, with_maker: false },
      "A key set",
      "A key set was removed on another computer. Its keys are still stored here.",
      "Delete the keys of a removed key set from this computer",
    ],
  ])("says a set removed elsewhere still has keys here: %o", (given, title, line, label) => {
    expect(removedWords(given)).toEqual({ title, line, label });
  });
});
