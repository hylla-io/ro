import { describe, expect, it } from "vitest";
import { MobileController } from "../controller.svelte";
import { copy } from "../copy";
import type { DeleteWarning, DeviceTabs, LibraryState } from "../ipc";
import { createMockTransport } from "../mock";
import {
  asksToConfirm,
  browsingTabs,
  deleteWording,
  isStale,
  openTabsInSpace,
  remoteTabsBySpace,
  sameLook,
  tabsInSpace,
} from "../model/spaces";

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

async function started(options: Parameters<typeof createMockTransport>[0] = {}) {
  const transport = createMockTransport(options);
  const app = new MobileController(transport);
  await app.start();
  return { app, transport };
}

const library = (spaces: string[]): LibraryState => ({
  spaces: spaces.map((id) => ({
    id,
    name: id,
    look: {},
    essentials: [],
    pinned: [],
    tabCount: 0,
  })),
  currentSpaceId: spaces[0] ?? null,
  tabSpaces: {},
  tabItems: {},
  devices: [],
  carefulDeletes: false,
  trash: [],
  sync: { pendingEdits: 0 },
});

describe("spaces in the controller", () => {
  it("leaves an applet's tab out of every space and count", () => {
    const tab = (id: string, url: string) => ({
      id,
      url,
      title: id,
      loading: false,
      progress: 1,
      canGoBack: false,
      canGoForward: false,
      private: false,
    });
    const tabs = [
      tab("t1", "https://a.test/"),
      tab("t2", "applet://lara/"),
      tab("t3", "https://b.test/"),
    ];
    const spaces = library(["work", "home"]);
    // Native puts an applet in no space; a tab with no space shows in the space shown.
    spaces.tabSpaces = { t1: "work", t3: "home" };
    expect(tabsInSpace(tabs, spaces, "work").map((each) => each.id)).toEqual(["t1"]);
    expect(tabsInSpace(tabs, spaces, null).map((each) => each.id)).toEqual(["t1", "t3"]);
    expect(openTabsInSpace(tabs, spaces, "home").map((each) => each.id)).toEqual(["t3"]);
    expect(browsingTabs(tabs)).toHaveLength(2);
  });

  it("reads the spaces at start and draws the space shown's tabs", async () => {
    const { app } = await started({ paired: true });
    expect(app.currentSpace?.name).toBe("Work");
    expect(app.library.devices.map((device) => device.name)).toEqual(["MacBook Pro", "iPad"]);
    expect(app.spaceTabs).toHaveLength(4);
    expect(app.openTabs).toHaveLength(4);
  });

  it("an unlinked device has one space of its own and works in it", async () => {
    const { app, transport } = await started();
    expect(app.library.spaces.map((space) => space.name)).toEqual(["Personal"]);
    const tab = app.state.tabs[0]!;
    await app.keepTab(tab.id);
    expect(app.currentSpace?.essentials.map((item) => item.url)).toEqual([tab.url]);
    expect(app.openTabs.map((each) => each.id)).not.toContain(tab.id);
    expect(app.notice).toBe(copy.keptIn("essentials", "Personal"));
    // Nothing spreads, so nothing asks.
    await app.removeItem(app.currentSpace!.essentials[0]!.id);
    expect(app.sheet).toBeNull();
    expect(app.currentSpace?.essentials).toEqual([]);
    expect(transport.calls.at(-1)?.args).toEqual({
      command: { kind: "removeItem", id: expect.any(String) },
    });
  });

  it("switching to an empty space shows its start page; a tab there brings it back", async () => {
    const { app } = await started({ paired: true });
    await app.selectSpace("space-home");
    expect(app.currentSpace?.name).toBe("Home");
    expect(app.activeTab).toBeNull();
    expect(app.blank).toBe(true);
    await app.stepSpace(false);
    expect(app.currentSpace?.name).toBe("Work");
    expect(app.activeTab).not.toBeNull();
    expect(await app.stepSpace(false)).toBe(false);
  });

  it("a delete that spreads asks first, then goes back to where it was asked", async () => {
    const { app } = await started({ paired: true });
    app.open("tabs");
    await app.removeItem("item-mail");
    expect(app.sheet).toBe("confirm");
    const wording = deleteWording(app.warning!);
    expect(wording.lines[0]).toBe(copy.spreadsTo(["MacBook Pro", "iPad"]));
    expect(wording.confirm).toBe(copy.remove);
    await app.confirmDelete();
    expect(app.sheet).toBe("tabs");
    expect(app.currentSpace?.essentials.map((item) => item.id)).not.toContain("item-mail");
    expect(app.library.trash[0]?.name).toBe("Proton Mail");
    expect(await app.restoreRemoved(app.library.trash[0]!.id)).toBe(true);
    expect(app.currentSpace?.essentials.map((item) => item.id)).toContain("item-mail");
  });

  it("cancelling a confirm changes nothing", async () => {
    const { app } = await started({ paired: true });
    await app.deleteSpace("space-home");
    expect(app.sheet).toBe("confirm");
    app.close();
    expect(app.sheet).toBeNull();
    expect(app.warning).toBeNull();
    expect(app.library.spaces).toHaveLength(2);
  });

  it("careful deletes says why a space with pages cannot go", async () => {
    const { app } = await started({ paired: true });
    await app.setCarefulDeletes(true);
    expect(app.library.carefulDeletes).toBe(true);
    await app.deleteSpace("space-work");
    expect(app.warning?.refusal).toBe("notEmpty");
    expect(deleteWording(app.warning!).confirm).toBeNull();
    await app.confirmDelete();
    expect(app.library.spaces).toHaveLength(2);
  });

  it("deleting the space being edited closes the editor too", async () => {
    const { app } = await started({ paired: true });
    app.open("tabs");
    app.editSpace("space-home");
    expect(app.sheet).toBe("space");
    await app.deleteSpace("space-home");
    await app.confirmDelete();
    expect(app.sheet).toBe("tabs");
    expect(app.library.spaces.map((space) => space.name)).toEqual(["Work"]);
  });

  it("makes, renames and reorders a space from the editor", async () => {
    const { app } = await started({ paired: true });
    app.editSpace(null);
    expect(await app.saveSpace("Trips", { icon: { symbol: 15 }, color: 3 })).toBe(true);
    expect(app.sheet).toBeNull();
    expect(app.currentSpace?.name).toBe("Trips");
    app.editSpace(app.currentSpace!.id);
    expect(await app.saveSpace("Travel", { icon: { symbol: 15 }, color: 4 })).toBe(true);
    expect(app.currentSpace?.name).toBe("Travel");
    expect(app.currentSpace?.look.color).toBe(4);
    await app.moveSpace(app.currentSpace!.id, false);
    expect(app.library.spaces.map((space) => space.name)).toEqual(["Work", "Travel", "Home"]);
    await app.moveSpace("space-work", true);
    expect(app.library.spaces.map((space) => space.name)).toEqual(["Travel", "Work", "Home"]);
  });

  it("moves a tab to another space, and the space shown follows the tab in front", async () => {
    const { app } = await started({ paired: true });
    const id = app.state.activeId!;
    app.startMove({ kind: "tab", id });
    expect(app.sheet).toBe("move");
    await app.moveTo("space-home");
    expect(app.sheet).toBeNull();
    expect(app.library.tabSpaces[id]).toBe("space-home");
    expect(app.currentSpace?.name).toBe("Home");
  });

  it("opens another device's tab here, in the space shown", async () => {
    const { app } = await started({ paired: true });
    app.open("tabs");
    await app.openRemote("https://docs.rs/tauri/latest/tauri/", "tauri - Rust");
    expect(app.sheet).toBeNull();
    expect(app.activeTab?.url).toBe("https://docs.rs/tauri/latest/tauri/");
    expect(app.library.tabSpaces[app.activeTab!.id]).toBe("space-work");
  });

  it("an Essential opens its own tab, once", async () => {
    const { app } = await started({ paired: true });
    await app.openItem("item-news");
    expect(app.currentSpace?.name).toBe("Home");
    const tab = app.activeTab!;
    expect(app.library.tabItems[tab.id]).toBe("item-news");
    const count = app.state.tabs.length;
    await app.openItem("item-news");
    expect(app.state.tabs).toHaveLength(count);
  });

  it("shows native's refusal in its own words", async () => {
    const { app } = await started({ paired: true });
    await app.selectSpace("gone");
    expect(app.notice).toBe("That space no longer exists.");
  });

  it("the Devices sheet asks native to watch the devices while any view of them shows", async () => {
    const { app, transport } = await started({ paired: true });
    const watches = () =>
      transport.calls
        .filter((call) => call.command === "sync_devices_watch")
        .map((call) => (call.args as { watching: boolean }).watching);
    app.open("devices");
    expect(app.sheet).toBe("devices");
    const first = app.watchDevices();
    const second = app.watchDevices();
    first();
    first();
    expect(watches()).toEqual([true]);
    second();
    await settle();
    expect(watches()).toEqual([true, false]);
  });

  it("hears another device's change", async () => {
    const { app, transport } = await started({ paired: true });
    transport.remote((library) => library.spaces.pop());
    await settle();
    expect(app.library.spaces.map((space) => space.name)).toEqual(["Work"]);
  });
});

describe("space rules the chrome reads", () => {
  const device = (tabs: DeviceTabs["tabs"]): DeviceTabs => ({
    id: "d",
    name: "Mac",
    kind: "Mac",
    tabs,
  });
  const tab = (url: string, spaceId?: string | null) => ({
    url,
    title: url,
    spaceId,
    active: false,
  });

  it("another device's tabs: every one, grouped by space, the space shown first, Other last", () => {
    const state = library(["a", "b", "c"]);
    const placed = device([
      tab("https://1/", "a"),
      tab("https://2/", "b"),
      tab("https://3/", "gone"),
      tab("https://4/", "b"),
      tab("https://5/"),
      tab("https://6/", null),
    ]);
    const shape = (current: string | null) =>
      remoteTabsBySpace(placed, state, current).map((group) => [
        group.id,
        group.name,
        group.tabs.map((each) => each.url),
      ]);
    const other = [null, copy.otherSpace, ["https://3/", "https://5/", "https://6/"]];
    // The space shown first; an empty space ("c") has no group.
    expect(shape("b")).toEqual([
      ["b", "b", ["https://2/", "https://4/"]],
      ["a", "a", ["https://1/"]],
      other,
    ]);
    // Library order after it; the space shown with none of its tabs is left out.
    expect(shape("c")).toEqual([
      ["a", "a", ["https://1/"]],
      ["b", "b", ["https://2/", "https://4/"]],
      other,
    ]);
    // No space shown: library order.
    expect(shape(null).map(([id]) => id)).toEqual(["a", "b", null]);
    // Nothing is lost: every tab is in exactly one group.
    expect(shape("a").flatMap(([, , urls]) => urls as string[])).toHaveLength(6);
    // An older build names no space: all of it under Other.
    const older = device([tab("https://7/"), tab("https://8/", null)]);
    expect(remoteTabsBySpace(older, state, "a")).toEqual([
      { id: null, name: copy.otherSpace, tabs: older.tabs },
    ]);
    expect(remoteTabsBySpace(device([]), state, "a")).toEqual([]);
  });

  it("a device not heard from for more than ten minutes is out of date", () => {
    const now = 10_000;
    const cases: Array<[string, number | null, boolean]> = [
      ["never heard of", null, false],
      ["just now", now, false],
      ["exactly ten minutes", now - 600, false],
      ["ten minutes and a second", now - 601, true],
      ["a day", now - 86_400, true],
      ["a clock ahead", now + 60, false],
    ];
    for (const [name, seen, stale] of cases) expect(isStale(seen, now), name).toBe(stale);
  });

  it("asks before a delete that spreads, is refused, or takes pages and tabs", () => {
    const base: DeleteWarning = {
      target: { kind: "space", id: "a", name: "A" },
      spreads: false,
      carefulDeletes: false,
      devices: [],
      items: 0,
      tabsHere: 0,
      restoreDays: 30,
    };
    const cases: Array<[string, Partial<DeleteWarning>, boolean]> = [
      ["an empty space here alone", {}, false],
      ["spreads", { spreads: true }, true],
      ["refused", { refusal: "lastSpace" }, true],
      ["takes tabs", { tabsHere: 2 }, true],
      ["takes pages", { items: 1 }, true],
    ];
    for (const [name, change, asks] of cases)
      expect(asksToConfirm({ ...base, ...change }), name).toBe(asks);
    const item: DeleteWarning = {
      ...base,
      target: {
        kind: "item",
        id: "i",
        title: "",
        url: "https://x/",
        shelf: "essentials",
        spaceId: "a",
        spaceName: "A",
      },
      items: 3,
    };
    expect(asksToConfirm(item)).toBe(false);
    expect(deleteWording(item).title).toBe(copy.removeItemTitle("https://x/", "essentials"));
  });

  it("says what a space takes with it", () => {
    expect(copy.spaceContents(3, 2)).toBe("3 kept pages go with it, and 2 tabs here close.");
    expect(copy.spaceContents(1, 0)).toBe("1 kept page goes with it.");
    expect(copy.spaceContents(0, 1)).toBe("1 tab here closes.");
    expect(copy.spaceContents(0, 0)).toBe("");
  });

  it("compares looks as native stores them", () => {
    expect(sameLook({}, { icon: null, color: 0, theme: null })).toBe(true);
    expect(sameLook({ color: 2 }, { color: 3 })).toBe(false);
  });
});
