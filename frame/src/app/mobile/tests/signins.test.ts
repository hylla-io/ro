import { describe, expect, it } from "vitest";
import { copy } from "../copy";
import type { LibraryState } from "../ipc";
import { askWording, loginSetsOf, signInsOf, spacesUsing, waitsForSignIns } from "../model/spaces";

// Sign-ins per space as the chrome reads them: offered only by a Mac that
// takes them, the spaces that hold a set, and the words of each question.

const library = (takesLogins: boolean): LibraryState => ({
  spaces: [
    { id: "w", name: "Work", look: {}, essentials: [], pinned: [], tabCount: 1, login: "L1" },
    { id: "h", name: "Home", look: {}, essentials: [], pinned: [], tabCount: 0 },
    { id: "b", name: "Bank", look: {}, essentials: [], pinned: [], tabCount: 0, login: "L1" },
  ],
  currentSpaceId: "w",
  tabSpaces: {},
  tabItems: {},
  devices: [],
  carefulDeletes: false,
  trash: [],
  sync: { pendingEdits: 0 },
  takesLogins,
  logins: [
    { id: "L1", name: "Office", spaceIds: ["w", "b"] },
    { id: "L2", name: "Spare", spaceIds: [] },
  ],
});

describe("sign-ins per space", () => {
  it("offers sets only when the Mac takes them", () => {
    expect(loginSetsOf(library(true)).map((set) => set.name)).toEqual(["Office", "Spare"]);
    expect(loginSetsOf(library(false))).toEqual([]);
    const { logins: _, ...older } = library(true);
    expect(loginSetsOf({ ...older, takesLogins: true })).toEqual([]);
  });

  it("names the spaces that use a set, in order", () => {
    const state = library(true);
    expect(spacesUsing(state.logins![0]!, state)).toEqual(["Work", "Bank"]);
    expect(spacesUsing(state.logins![1]!, state)).toEqual([]);
  });

  it("describes a space's own sign-ins in words, and Main not at all", () => {
    const state = library(true);
    expect(signInsOf(state.spaces[0]!, state)).toBe("Office sign-ins");
    expect(signInsOf(state.spaces[1]!, state)).toBeNull();
    expect(signInsOf(state.spaces[0]!, library(false))).toBeNull();
  });

  it("asks before a waiting space takes Main sign-ins, and says what to do", () => {
    const ask = { spaceId: "w", spaceName: "Work", tabs: 2 };
    expect(askWording({ kind: "useMain", tabId: "t1", ask })).toEqual({
      title: "Use Main sign-ins in Work?",
      lines: [
        "Its 2 tabs here open with this device's Main sign-ins. You may be signed out there.",
      ],
      confirm: "Use Main",
      danger: false,
    });
  });

  it("asks in plain words, with the owner's question for a move", () => {
    const ask = { spaceId: "w", spaceName: "Work", tabs: 1 };
    expect(askWording({ kind: "moveTab", tabId: "t1", ask })).toEqual({
      title: "Move to Work?",
      lines: ["It uses other sign-ins. The page reloads and you may be signed out there."],
      confirm: "Move",
      danger: false,
    });
    const change = askWording({
      kind: "spaceLogin",
      id: "w",
      login: null,
      ask: { ...ask, tabs: 3 },
    });
    expect(change.title).toBe("Change sign-ins of Work?");
    expect(change.lines).toEqual(["Its 3 open tabs here reload and you may be signed out there."]);
    expect(change.confirm).toBe(copy.change);
    expect(copy.loginAskBody(1)).toBe("Its open tab here reloads and you may be signed out there.");
    const remove = askWording({ kind: "deleteLogins", id: "L2", name: "Spare" });
    expect(remove.title).toBe("Sign out of these sites?");
    expect(remove.lines[0]).toBe("These sign-ins will be removed.");
    expect(remove.danger).toBe(true);
  });
});

describe("a Mac that stops sending sign-ins", () => {
  it("leaves the tabs it names waiting, with words that say why", () => {
    const state = { ...library(false), waitingTabs: ["t1"] };
    expect(waitsForSignIns(state, "t1")).toBe(true);
    expect(waitsForSignIns(state, "t2")).toBe(false);
    expect(waitsForSignIns(library(true), "t1")).toBe(false);
    // Right whether the Mac is away or reachable but older.
    expect(copy.signInsWaiting).toBe(
      "This space's sign-ins are not available. Update ro on your Mac, or wait until it is reachable.",
    );
  });
});
