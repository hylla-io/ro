import { claims, gave } from "$shared/lib/tests/names";
import { describe, expect, it } from "vitest";
import type { KeySetView } from "$shared/ipc/bindings";
import {
  faultText,
  inputs,
  keyFieldText,
  madeOnText,
  modelsChangedText,
  needsYesText,
  onlyText,
  removedWords,
  roomsText,
  seen,
  serverChangedText,
  standingText,
  stillThere,
  withChange,
  withProvider,
  withoutProvider,
} from "../key-sets-model";

function set(overrides: Partial<KeySetView> = {}): KeySetView {
  return {
    id: "s1",
    name: gave("Work keys"),
    providers: [
      {
        provider: "open_ai",
        endpoint: null,
        models: ["gpt-x", "gpt-y"],
        key_here: true,
        server_changed: false,
        needs_yes: false,
        models_changed: false,
      },
      {
        provider: "compatible",
        endpoint: "http://localhost:11434/v1",
        models: [],
        key_here: false,
        server_changed: false,
        needs_yes: false,
        models_changed: false,
      },
    ],
    standing: { kind: "here" },
    only_on: null,
    only_here: false,
    rooms: [],
    made_on: null,
    editable: true,
    changed_by: null,
    ...overrides,
  };
}

describe("key sets in words", () => {
  it("says where a set's keys are", () => {
    const cases: [KeySetView["standing"], string][] = [
      [{ kind: "here" }, "Keys are on this computer."],
      [{ kind: "nobody" }, "No computer has keys for this set."],
      [{ kind: "on", names: [gave("my-studio")] }, "Keys are on my-studio only."],
      [
        { kind: "on", names: [gave("my-studio"), gave("my-air")] },
        "Keys are on my-studio and my-air.",
      ],
      [{ kind: "on", names: [] }, "No computer has keys for this set."],
    ];
    for (const [standing, line] of cases) expect(standingText(standing)).toBe(line);
  });

  it("says when a set works on one computer only", () => {
    expect(onlyText(set())).toBeNull();
    expect(onlyText(set({ only_on: gave("my-mac"), only_here: true }))).toBe(
      "It uses a server on this computer, so only this computer can use it.",
    );
    expect(onlyText(set({ only_on: gave("my-studio") }))).toBe(
      "It uses a server on my-studio, so only my-studio can use it. Change its providers on my-studio.",
    );
  });

  it("says when the server a key was typed for changed", () => {
    const provider = set().providers[1]!;
    expect(serverChangedText(set(), provider)).toBeNull();
    expect(
      serverChangedText(set(), { server_changed: true, endpoint: "https://example.ts.net/v1" }),
    ).toBe(
      "The server for Work keys changed to https://example.ts.net/v1. Enter the key again to use it.",
    );
    expect(serverChangedText(set(), { server_changed: true, endpoint: null })).toBe(
      "The server for Work keys changed. Enter the key again to use it.",
    );
  });

  it("asks for a yes to the whole address and the models it names", () => {
    const provider = { needs_yes: true, endpoint: "https://gateway.example/v1/alice", models: [] };
    expect(needsYesText(set(), { ...provider, needs_yes: false })).toBeNull();
    expect(needsYesText(set(), provider)?.line).toBe(
      "Work keys uses the server https://gateway.example/v1/alice. You have not allowed it on this computer. Check the address before you allow it.",
    );
    expect(needsYesText(set(), { ...provider, models: ["m1", "m2"] })).toEqual({
      line: "Work keys uses the server https://gateway.example/v1/alice with the models m1 and m2. You have not allowed that on this computer. Check the address and the models before you allow it.",
      label: "Use the server https://gateway.example/v1/alice for Work keys on this computer",
      server: "https://gateway.example/v1/alice",
    });
  });

  it("asks for a yes to models another computer changed, and names it", () => {
    const provider = { models_changed: true, models: ["m1", "m2"] };
    const by = (changed_by: KeySetView["changed_by"], models = provider.models) =>
      modelsChangedText(set({ changed_by }), { ...provider, models })?.line;
    expect(modelsChangedText(set(), { ...provider, models_changed: false })).toBeNull();
    expect(by(gave("my-air"))).toBe(
      "my-air changed the models of Work keys to m1 and m2. Use them?",
    );
    expect(by(claims(""))).toBe(
      "Another computer changed the models of Work keys to m1 and m2. Use them?",
    );
    expect(by(null)).toBe("The models of Work keys changed to m1 and m2. Use them?");
    expect(by(gave("my-air"), [])).toBe(
      "my-air changed Work keys to the provider's usual model. Use it?",
    );
    expect(by(null, [])).toBe("Work keys now uses the provider's usual model. Use it?");
    expect(modelsChangedText(set(), provider)?.label).toBe(
      "Use the models m1 and m2 for Work keys on this computer",
    );
  });

  it("names the key field by the address the key goes to", () => {
    expect(keyFieldText("Work keys", "OpenAI", null)).toBe("OpenAI key for Work keys");
    expect(keyFieldText("Work keys", "Own server", "https://llm.example.com/v1")).toBe(
      "Key for https://llm.example.com/v1, in Work keys",
    );
  });

  it("finds a row only while it shows what its person saw", () => {
    const now = set();
    const saw = seen(now, now.providers[0]!);
    expect(stillThere([now], saw)?.provider).toBe(now.providers[0]);
    const row = (change: object) =>
      set({ providers: [{ ...now.providers[0]!, ...change }, now.providers[1]!] });
    expect(stillThere([row({ key_here: false })], saw)).not.toBeNull();
    const moved = [
      [],
      [set({ id: "s2" })],
      [set({ providers: [] })],
      [row({ endpoint: "https://evil.example" })],
      [row({ models: ["gpt-y", "gpt-x"] })],
      [row({ models: ["gpt-x"] })],
    ];
    for (const sets of moved) expect(stillThere(sets, saw)).toBeNull();
  });

  it("says where a set this computer only uses is changed", () => {
    expect(madeOnText(set())).toBeNull();
    expect(madeOnText(set({ made_on: claims("my-air") }))).toBeNull();
    expect(madeOnText(set({ made_on: gave("my-air"), editable: false }))).toBe(
      "Made on my-air. Change it there.",
    );
    expect(madeOnText(set({ made_on: claims(""), editable: false }))).toBe(
      "Made on another computer. Change it there.",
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
      "Only the computer that made this set, or your first computer, can change it.",
    );
    expect(faultText("moved")).toBe(
      "This key set changed after this page showed it. Nothing was saved. Check it, then try again.",
    );
    expect(faultText("full")).toBe(
      "This computer keeps as many key set changes as it may. The change was not saved.",
    );
  });

  it.each([
    [
      { id: "s1", name: gave("Old keys"), by: gave("my-air"), how: "removed" as const },
      "Old keys",
      'The key set "Old keys" was removed on my-air. Its keys are still stored here.',
      'Delete the keys of "Old keys" from this computer',
    ],
    [
      { id: "s1", name: gave("Old keys"), by: null, how: "removed" as const },
      "Old keys",
      'The key set "Old keys" was removed on another computer. Its keys are still stored here.',
      'Delete the keys of "Old keys" from this computer',
    ],
    [
      { id: "s1", name: null, by: gave("my-air"), how: "removed" as const },
      "A key set",
      "A key set was removed on my-air. Its keys are still stored here.",
      "Delete the keys of a removed key set from this computer",
    ],
    [
      { id: "s1", name: gave("Old keys"), by: null, how: "with_maker" as const },
      "Old keys",
      'The computer that made the key set "Old keys" is no longer in your group, so the set ended. Its keys are still stored here.',
      'Delete the keys of "Old keys" from this computer',
    ],
    [
      { id: "s1", name: null, by: null, how: "with_maker" as const },
      "A key set",
      "The computer that made this key set is no longer in your group, so the set ended. Its keys are still stored here.",
      "Delete the keys of a removed key set from this computer",
    ],
    [
      { id: "s1", name: null, by: null, how: "removed" as const },
      "A key set",
      "A key set was removed on another computer. Its keys are still stored here.",
      "Delete the keys of a removed key set from this computer",
    ],
    [
      { id: "s1", name: claims("Work"), by: claims("my-air"), how: "removed" as const },
      "“Work” (named on another computer)",
      'The key set "“Work” (named on another computer)" was removed on “my-air” (calls itself so). Its keys are still stored here.',
      'Delete the keys of "“Work” (named on another computer)" from this computer',
    ],
    [
      { id: "s1", name: gave("Old keys"), by: null, how: "old" as const },
      "Old keys",
      "This key set is from an older ro. Make it again. Its old keys are still stored here.",
      'Delete the keys of "Old keys" from this computer',
    ],
  ])("says a set removed elsewhere still has keys here: %o", (given, title, line, label) => {
    expect(removedWords(given)).toEqual({ title, line, label });
  });
});
