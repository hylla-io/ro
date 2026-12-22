import { describe, expect, it } from "vitest";
import { MobileController } from "../controller.svelte";
import { HistoryModel } from "../history.svelte";
import type { State } from "../ipc";
import { createMockTransport } from "../mock";

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

async function started(options: Parameters<typeof createMockTransport>[0] = {}) {
  const transport = createMockTransport(options);
  const app = new MobileController(transport);
  await app.start();
  return { app, transport };
}

const commands = (transport: ReturnType<typeof createMockTransport>) =>
  transport.calls.map((call) => call.command);

/** What the chrome reads at launch, in order: the state, the spaces, the applets, then the pictures. */
const STARTUP_READS = ["mobile_bootstrap", "library", "applets_list", "page_icons", "tab_previews"];

describe("MobileController", () => {
  it("listens before it reads, and projects the bootstrap state", async () => {
    const { app, transport } = await started();
    expect(app.ready).toBe(true);
    expect(app.state.tabs).toHaveLength(4);
    expect(app.activeTab?.id).toBe(app.state.activeId);
    expect(commands(transport)).toEqual(STARTUP_READS);
  });

  it("draws native's tab previews, never a private or a closed tab's", async () => {
    const { app, transport } = await started();
    const first = app.state.activeId!;
    const image = "data:image/jpeg;base64,/9j/4AAQ";
    transport.preview({ id: first, image });
    expect(app.previewOf(first)).toBe(image);
    transport.preview({ id: first, image: "https://example.com/shot.jpg" });
    expect(app.previewOf(first)).toBeNull();
    transport.preview({ id: first, image });
    await app.closeTab(first);
    expect(app.previewOf(first)).toBeNull();
    const secret = await transport.invoke("tab_open", {
      url: "https://private.example/",
      private: true,
    });
    transport.preview({ id: secret, image });
    expect(app.previewOf(secret)).toBeNull();
  });

  it("reads the applets at start and takes the list native sends after a pairing", async () => {
    const { app, transport } = await started({ paired: true });
    expect(app.applets.map((applet) => applet.name)).toEqual(["lara"]);
    await transport.invoke("applet_pair", {
      link: "ro-applet://pair?name=notes&base=https%3A%2F%2Fm.ts.net&secret=s",
    });
    expect(app.applets.map((applet) => applet.name)).toEqual(["lara", "notes"]);
    await transport.invoke("applet_remove", { name: "lara" });
    expect(app.applets.map((applet) => applet.name)).toEqual(["notes"]);
  });

  it("an applet takes the whole screen: no bars, in no space, its one tab reused", async () => {
    const { app, transport } = await started({ paired: true });
    await app.setPageLayout("standard");
    const before = app.state.activeId;
    const tabs = app.spaceTabs.length;
    const all = app.browsingTabs.length;
    expect(app.navigationShown).toBe(true);
    app.open("tabs");
    await app.openApplet("lara");
    expect(app.sheet).toBeNull();
    expect(app.frontApplet).toBe("lara");
    expect(app.navigationShown).toBe(false);
    // Left out of the space's tabs and every count.
    expect(app.spaceTabs).toHaveLength(tabs);
    expect(app.browsingTabs).toHaveLength(all);
    expect(app.state.tabs).toHaveLength(all + 1);
    // A sheet over the applet still shows no bars.
    app.open("tabs");
    expect(app.navigationShown).toBe(false);
    // Option-Command-T over an applet opens the switcher.
    app.close();
    await app.toggleNavigation();
    expect(app.sheet).toBe("tabs");
    // Opening it again reuses its tab; the one in front asks nothing.
    const id = app.state.activeId;
    await app.activate(before!);
    await app.openApplet("lara");
    expect(app.state.activeId).toBe(id);
    expect(app.state.tabs).toHaveLength(all + 1);
    const opens = commands(transport).filter((command) => command === "applet_open").length;
    await app.openApplet("lara");
    expect(commands(transport).filter((command) => command === "applet_open")).toHaveLength(opens);
  });

  it("an applet takes the whole screen in the whole-screen layout too, bars shown or not", async () => {
    const { app } = await started({ paired: true });
    expect(app.whole).toBe(true);
    await app.setNavigation(true);
    expect(app.navigationShown).toBe(true);
    await app.openApplet("lara");
    expect(app.frontApplet).toBe("lara");
    expect(app.navigationShown).toBe(false);
    // Option-Command-T opens the switcher, never the bars, over an applet.
    await app.toggleNavigation();
    expect(app.sheet).toBe("tabs");
    expect(app.navigationShown).toBe(false);
  });

  it("lets a state event outrank a slower startup read", async () => {
    const transport = createMockTransport();
    const newer: State = { ...transport.snapshot(), tabs: [], activeId: null };
    const original = transport.invoke.bind(transport);
    let deliver: (state: State) => void = () => undefined;
    transport.onState = async (handler) => {
      deliver = handler;
      return () => undefined;
    };
    transport.invoke = async (command, args) => {
      const reply = await original(command, args);
      if (command === "mobile_bootstrap") deliver(newer);
      return reply;
    };
    const app = new MobileController(transport);
    await app.start();
    expect(app.state.tabs).toEqual([]);
  });

  it("navigates the current tab with what was typed", async () => {
    const { app, transport } = await started();
    app.open("search");
    expect(app.overlay).toBe(true);
    await app.submit("  rust book ");
    expect(app.sheet).toBeNull();
    expect(transport.calls.at(-1)).toEqual({
      command: "tab_navigate",
      args: { id: app.state.activeId, input: "rust book" },
    });
    expect(app.activeTab?.url).toBe("https://duckduckgo.com/?q=rust%20book");
  });

  it("opens a new tab only once its address is submitted", async () => {
    const { app, transport } = await started();
    app.startNewTab(true);
    expect(app.sheet).toBe("search");
    app.close();
    expect(commands(transport)).toEqual(STARTUP_READS);
    app.startNewTab(true);
    await app.submit("example.com");
    expect(transport.calls.at(-1)).toEqual({
      command: "tab_open",
      args: { url: "example.com", private: true },
    });
    expect(app.activeTab?.private).toBe(true);
    expect(app.state.tabs).toHaveLength(5);
  });

  it("ignores an empty submission", async () => {
    const { app, transport } = await started();
    app.open("search");
    await app.submit("   ");
    expect(app.sheet).toBe("search");
    expect(commands(transport)).toEqual(STARTUP_READS);
  });

  it("opens a known page in a new tab from a private one", async () => {
    const { app, transport } = await started();
    app.startNewTab(true);
    await app.submit("private.example");
    await app.visit("https://example.com/");
    expect(transport.calls.at(-1)).toEqual({
      command: "tab_open",
      args: { url: "https://example.com/", private: false },
    });
  });

  it("shows a notice when native refuses, and changes nothing", async () => {
    const { app, transport } = await started();
    const before = app.state.tabs.length;
    const first = app.state.tabs[0]!.id;
    transport.failNext("tab_close");
    await app.closeTab(first);
    expect(app.notice).toBe("That did not work. Try again.");
    expect(app.state.tabs).toHaveLength(before);
    app.dismissNotice();
    expect(app.notice).toBeNull();
    app.dispose();
  });

  it("goes back only when the tab can", async () => {
    const { app, transport } = await started();
    await app.back();
    expect(commands(transport).at(-1)).toBe("tab_back");
    await app.back();
    expect(commands(transport).filter((command) => command === "tab_back")).toHaveLength(1);
    await app.forward();
    expect(commands(transport).at(-1)).toBe("tab_forward");
  });

  it("opens the Pencil test page in a new tab, closing settings", async () => {
    const { app, transport } = await started();
    const before = app.state.tabs.length;
    app.open("settings");
    await app.openPencilTest();
    expect(app.sheet).toBeNull();
    expect(transport.calls.at(-1)).toEqual({ command: "pencil_test_open", args: {} });
    expect(app.state.tabs).toHaveLength(before + 1);
    expect(app.activeTab?.title).toBe("Pencil test");
    transport.failNext("pencil_test_open");
    await app.openPencilTest();
    expect(app.notice).toBe("That did not work. Try again.");
    app.dispose();
  });

  it("shares and finds in the current page, closing the menu", async () => {
    const { app, transport } = await started();
    app.open("menu");
    await app.share();
    expect(app.sheet).toBeNull();
    expect(transport.calls.at(-1)).toEqual({
      command: "tab_share",
      args: { id: app.state.activeId },
    });
    app.open("menu");
    await app.findInPage();
    expect(app.sheet).toBeNull();
    expect(commands(transport).at(-1)).toBe("tab_find");
  });

  it("stops a loading page and reloads a loaded one", async () => {
    const { app, transport } = await started({ loadMs: 10_000 });
    await app.reloadOrStop();
    expect(commands(transport).at(-1)).toBe("tab_reload");
    expect(app.activeTab?.loading).toBe(true);
    await app.reloadOrStop();
    expect(commands(transport).at(-1)).toBe("tab_stop");
  });

  it("refuses a pasted text that is not a pairing link without sending it", async () => {
    const { app, transport } = await started();
    expect(await app.pair("https://example.com")).toBe(false);
    expect(commands(transport)).toEqual(STARTUP_READS);
    expect(app.notice).toBe("That is not a pairing link for ro.");
    app.dispose();
  });

  it("is not paired until the Mac approves, and shows the code meanwhile", async () => {
    const { app, transport } = await started();
    expect(await app.pair("ro-sync://pair?v=1&host=mac.ts.net&secret=s3")).toBe(true);
    expect(app.state.sync.paired).toBe(false);
    expect(app.state.sync.pairing?.stage).toBe("waiting");
    expect(app.state.sync.pairing?.code).toBe("472 915");
    expect(app.sheet).toBe("settings");
    expect(commands(transport)).not.toContain("sync_now");
    transport.approve();
    await settle();
    expect(app.state.sync.paired).toBe(true);
    expect(app.state.sync.pairing ?? null).toBeNull();
  });

  it("forgets a pairing the Mac did not approve, and a cancelled one", async () => {
    const { app, transport } = await started();
    await app.pair("ro-sync://pair?v=1&host=mac.ts.net&secret=s3");
    transport.endPairing("Your Mac did not approve this device, so it is not paired.");
    await settle();
    expect(app.state.sync.paired).toBe(false);
    expect(app.state.sync.pairing?.stage).toBe("ended");
    await app.cancelPairing();
    expect(app.state.sync.pairing ?? null).toBeNull();
    await app.scan();
    expect(commands(transport)).toContain("sync_scan");
  });

  it("pairs, syncs and unpairs", async () => {
    const { app, transport } = await started({ now: () => 1_700_000_000 });
    expect(await app.pair("ro-sync://pair?v=1&host=mac.ts.net&secret=s3")).toBe(true);
    transport.approve();
    await settle();
    expect(app.state.sync.paired).toBe(true);
    await app.syncNow();
    expect(app.state.sync.lastSyncAt).toBe(1_700_000_000);
    // A sync brings the rooms too, so they no longer read as not synced.
    expect(app.library.sync.lastExchangeAt).toBe(1_700_000_000);
    await app.unpair();
    expect(app.state.sync.paired).toBe(false);
  });

  it("shows a notice native sends, and hears none once disposed", async () => {
    const { app, transport } = await started();
    transport.notify("Paired with mac.tail1234.ts.net. Syncing history now.");
    expect(app.notice).toBe("Paired with mac.tail1234.ts.net. Syncing history now.");
    app.dismissNotice();
    app.dispose();
    transport.notify("late");
    expect(app.notice).toBeNull();
  });

  it("says the Mac is unreachable when a sync fails", async () => {
    const { app } = await started();
    await app.syncNow();
    expect(app.syncing).toBe(false);
    expect(app.notice).toBe("Mac not reachable. Is Tailscale on?");
    app.dispose();
  });

  it("saves one setting without touching the other", async () => {
    const { app, transport } = await started();
    await app.setSearchEngine("google");
    expect(transport.calls.at(-1)).toEqual({
      command: "settings_set",
      args: {
        settings: {
          searchEngine: "google",
          contentBlocking: true,
          pageLayout: "whole",
          globalPrivacyControl: true,
          removeTrackingCodes: false,
          roundPageSize: false,
          strictRooms: false,
          blockCookieBanners: false,
          copyCleanLinks: true,
          reportAfterScreenshot: true,
          httpsWarning: false,
          fraudWarnings: true,
        },
      },
    });
    await app.setContentBlocking(false);
    expect(app.state.settings).toEqual({
      searchEngine: "google",
      contentBlocking: false,
      pageLayout: "whole",
      globalPrivacyControl: true,
      removeTrackingCodes: false,
      roundPageSize: false,
      strictRooms: false,
      blockCookieBanners: false,
      copyCleanLinks: true,
      reportAfterScreenshot: true,
      httpsWarning: false,
      fraudWarnings: true,
    });
  });

  it("saves each page privacy choice on its own, and can turn it back", async () => {
    const { app, transport } = await started();
    expect(app.state.settings.removeTrackingCodes).toBe(false);
    await app.setRemoveTrackingCodes(true);
    expect(app.state.settings.removeTrackingCodes).toBe(true);
    expect(app.state.settings.globalPrivacyControl).toBe(true);
    await app.setGlobalPrivacyControl(false);
    await app.setRemoveTrackingCodes(false);
    await app.setRemoveTrackingCodes(true);
    expect(transport.calls.at(-1)).toEqual({
      command: "settings_set",
      args: {
        settings: {
          searchEngine: "duckduckgo",
          contentBlocking: true,
          pageLayout: "whole",
          globalPrivacyControl: false,
          removeTrackingCodes: true,
          roundPageSize: false,
          strictRooms: false,
          blockCookieBanners: false,
          copyCleanLinks: true,
          reportAfterScreenshot: true,
          httpsWarning: false,
          fraudWarnings: true,
        },
      },
    });
    await app.setCopyCleanLinks(false);
    expect(transport.calls.at(-1)).toEqual({
      command: "settings_set",
      args: {
        settings: {
          searchEngine: "duckduckgo",
          contentBlocking: true,
          pageLayout: "whole",
          globalPrivacyControl: false,
          removeTrackingCodes: true,
          roundPageSize: false,
          strictRooms: false,
          blockCookieBanners: false,
          copyCleanLinks: false,
          reportAfterScreenshot: true,
          httpsWarning: false,
          fraudWarnings: true,
        },
      },
    });
  });

  it("saves the fraudulent-website warning on its own, and can turn it back", async () => {
    const { app, transport } = await started();
    expect(app.state.settings.fraudWarnings).toBe(true);
    await app.setFraudWarnings(false);
    expect(app.state.settings.fraudWarnings).toBe(false);
    expect(app.state.settings.globalPrivacyControl).toBe(true);
    expect(transport.calls.at(-1)).toMatchObject({
      command: "settings_set",
      args: { settings: { fraudWarnings: false, globalPrivacyControl: true } },
    });
    await app.setFraudWarnings(true);
    expect(app.state.settings.fraudWarnings).toBe(true);
  });

  it("asks native for the address to copy, and copies it as it is when native cannot answer", async () => {
    const { app, transport } = await started();
    await expect(app.cleanLink("https://shop.example/b?utm_source=x&id=7")).resolves.toEqual({
      clean: "https://shop.example/b?id=7",
      changed: true,
    });
    expect(transport.calls.at(-1)).toEqual({
      command: "link_clean",
      args: { url: "https://shop.example/b?utm_source=x&id=7" },
    });
    const broken = new MobileController({
      ...transport,
      invoke: async () => {
        throw new Error("gone");
      },
    });
    await expect(broken.cleanLink("https://shop.example/b?utm_source=x")).resolves.toEqual({
      clean: "https://shop.example/b?utm_source=x",
      changed: false,
    });
    app.dispose();
  });

  it("saves each room privacy app setting on its own", async () => {
    const { app } = await started();
    await app.setStrictRooms(true);
    await app.setRoundPageSize(true);
    await app.setBlockCookieBanners(true);
    await app.setRoundPageSize(false);
    await app.setHttpsWarning(true);
    expect(app.state.settings).toMatchObject({
      roundPageSize: false,
      strictRooms: true,
      blockCookieBanners: true,
      removeTrackingCodes: false,
      httpsWarning: true,
    });
  });

  it("reports the page rect with the sheet's area, once per change", async () => {
    const layouts: unknown[] = [];
    const { app } = await started({ onLayout: (layout) => layouts.push(layout) });
    const insets = { top: 59, right: 0, bottom: 84, left: 0 };
    const none = { overlay: false, cover: null };
    const portrait = { width: 393, height: 852 };
    const landscape = { width: 852, height: 393 };
    app.reportLayout(insets, portrait, none);
    await settle();
    app.reportLayout(insets, portrait, none);
    await settle();
    // Turned, with the same insets: native must place the page again.
    app.reportLayout(insets, landscape, none);
    await settle();
    app.open("tabs");
    app.reportLayout(insets, landscape, { overlay: true, cover: null });
    await settle();
    const cover = { x: 0, y: 400, width: 393, height: 452 };
    app.open("menu");
    app.reportLayout(insets, landscape, { overlay: false, cover });
    await settle();
    expect(layouts).toEqual([
      { ...insets, ...none, ...portrait, whole: true, navigation: false },
      { ...insets, ...none, ...landscape, whole: true, navigation: false },
      { ...insets, overlay: true, cover: null, ...landscape, whole: true, navigation: true },
      { ...insets, overlay: false, cover, ...landscape, whole: true, navigation: true },
    ]);
  });

  it("whole screen: the bars show when asked, or when the page cannot stand alone", async () => {
    const { app, transport } = await started();
    expect(app.whole).toBe(true);
    expect(app.navigationShown).toBe(false);
    await app.toggleNavigation();
    expect(transport.calls.at(-1)).toEqual({
      command: "chrome_navigation",
      args: { shown: true },
    });
    expect(app.navigationShown).toBe(true);
    await app.toggleNavigation();
    expect(app.navigationShown).toBe(false);
    app.open("menu");
    expect(app.navigationShown).toBe(true);
    app.close();
    app.say("Link copied");
    expect(app.navigationShown).toBe(true);
    app.dismissNotice();
    expect(app.navigationShown).toBe(false);
    app.startNewTab();
    app.close();
    await app.activate(app.state.tabs[0]!.id);
    await transport.invoke("tab_open", { url: null, private: false });
    expect(app.blank).toBe(true);
    expect(app.navigationShown).toBe(true);
  });

  it("says the page waits for the blocker while native holds it, with the bars", async () => {
    const { app } = await started({ blocker: "preparing" });
    expect(app.blank).toBe(false);
    expect(app.whole).toBe(true);
    expect(app.blockerWait).toBe(true);
    // The page cannot stand alone: the bars show, as for a failed load.
    expect(app.navigationShown).toBe(true);
    // Nothing waits with blocking off.
    await app.setContentBlocking(false);
    expect(app.blockerWait).toBe(false);
  });

  it("does not wait on a ready, late or failed blocker, or on the start page", async () => {
    for (const blocker of ["ready", "late", "failed", "off"] as const) {
      const { app } = await started({ blocker });
      expect(app.blockerWait, blocker).toBe(false);
    }
    const { app } = await started({ blocker: "preparing", empty: true });
    expect(app.blank).toBe(true);
    expect(app.blockerWait).toBe(false);
  });

  it("asks native to make the blocker's list again", async () => {
    const { app, transport } = await started({ blocker: "failed" });
    await app.retryBlocker();
    expect(commands(transport).at(-1)).toBe("blocker_retry");
    expect(app.state.blocker).toBe("ready");
  });

  it("standard keeps the bars and ignores the toggle", async () => {
    const { app, transport } = await started();
    await app.setPageLayout("standard");
    expect(app.state.settings.pageLayout).toBe("standard");
    expect(app.navigationShown).toBe(true);
    const before = transport.calls.length;
    await app.toggleNavigation();
    expect(transport.calls).toHaveLength(before);
  });

  it("a new page layout starts with the navigation put away", async () => {
    const { app } = await started();
    await app.setNavigation(true);
    expect(app.state.navigation).toBe(true);
    await app.setPageLayout("standard");
    await app.setPageLayout("whole");
    expect(app.state.navigation).toBe(false);
  });

  it("answers the shortcuts while the chrome has focus", async () => {
    const { app, transport } = await started();
    const key = (code: string, extra: Partial<KeyboardEvent> = {}) => ({
      code,
      metaKey: true,
      altKey: false,
      ctrlKey: false,
      shiftKey: false,
      ...extra,
    });
    expect(app.shortcut(key("KeyT"))).toBe(false);
    expect(app.shortcut(key("KeyT", { altKey: true }))).toBe(true);
    await settle();
    expect(transport.calls.at(-1)?.command).toBe("chrome_navigation");
    expect(app.shortcut(key("KeyL"))).toBe(true);
    expect(app.sheet).toBe("search");
    expect(app.target).toEqual({ kind: "active" });
  });

  it("does what native asks when a keyboard shortcut runs", async () => {
    const { app, transport } = await started();
    // (command, the sheet it opens, the address target)
    const cases = [
      ["newTab", "search", { kind: "new", private: false }],
      ["newPrivateTab", "search", { kind: "new", private: true }],
      ["address", "search", { kind: "active" }],
      ["tabs", "tabs", null],
      ["history", "history", null],
      ["settings", "settings", null],
    ] as const;
    for (const [command, sheet, target] of cases) {
      app.close();
      transport.command(command);
      expect(app.sheet, command).toBe(sheet);
      if (target) expect(app.target, command).toEqual(target);
      // Escape while a sheet is open: native asks the chrome to close it.
      transport.command("closeSheet");
      expect(app.sheet, command).toBe(null);
    }
    // Native ran the shortcut; the chrome sent nothing for it.
    expect(commands(transport)).toEqual(STARTUP_READS);
  });

  it("toggles the sidebar on an iPad and shows the tabs on a phone", async () => {
    const { app, transport } = await started();
    app.wide = true;
    await app.setNavigation(true);
    expect(app.sidebar).toBe(true);
    transport.command("toggleSidebar");
    await settle();
    expect(app.sidebar).toBe(false);
    transport.command("toggleSidebar");
    await settle();
    expect(app.sidebar).toBe(true);
    // Whole screen with the bars away: they come back with the sidebar.
    await app.setNavigation(false);
    app.sidebar = false;
    transport.command("toggleSidebar");
    await settle();
    expect(app.sidebar).toBe(true);
    expect(app.state.navigation).toBe(true);
    app.wide = false;
    transport.command("toggleSidebar");
    expect(app.sheet).toBe("tabs");
  });

  it("duplicates a tab, private as it was, and skips a new tab", async () => {
    const { app, transport } = await started();
    const first = app.state.tabs[0]!;
    await app.duplicate(first.id);
    expect(transport.calls.at(-1)).toEqual({
      command: "tab_open",
      args: { url: first.url, private: first.private },
    });
    expect(app.state.tabs).toHaveLength(5);
    const before = transport.calls.length;
    await app.duplicate("no-such-tab");
    await transport.invoke("tab_open", { url: null, private: false });
    await app.duplicate(app.state.activeId!);
    expect(transport.calls).toHaveLength(before + 1);
  });

  it("opens the keyboard and trackpad test page", async () => {
    const { app, transport } = await started();
    app.open("settings");
    await app.openKeyboardTest();
    expect(app.sheet).toBeNull();
    expect(transport.calls.at(-1)?.command).toBe("keyboard_test_open");
    expect(app.activeTab?.url).toBe("https://keyboard-test.ro.invalid/");
  });

  it("opens the address field when native asks, as for Command-L on a page", async () => {
    const { app, transport } = await started({ empty: true });
    transport.command("address");
    expect(app.sheet).toBe("search");
    expect(app.target).toEqual({ kind: "new", private: false });
  });

  it("stops projecting after it is disposed", async () => {
    const { app, transport } = await started();
    app.dispose();
    await transport.invoke("tab_close", { id: app.state.tabs[0]!.id });
    expect(app.state.tabs).toHaveLength(4);
  });
});

describe("split screen on iPad", () => {
  it("opens a tab beside the one in front; the new one is focused, and Close split ends it", async () => {
    const { app } = await started({ device: "iPad" });
    const [first, second] = app.state.tabs;
    expect(app.canSplit).toBe(true);
    expect(app.canOpenBeside(first!.id)).toBe(false);
    expect(app.canOpenBeside(second!.id)).toBe(true);
    app.open("tabs");
    await app.openBeside(second!.id);
    expect(app.sheet).toBeNull();
    expect(app.split?.panes).toEqual([first!.id, second!.id]);
    expect(app.split?.shown).toBe(true);
    expect(app.activeTab?.id).toBe(second!.id);
    expect(app.inSplit(first!.id) && app.inSplit(second!.id)).toBe(true);
    // Another tab in front alone: the split stays, but does not show.
    await app.activate(app.state.tabs[2]!.id);
    expect(app.split?.shown).toBe(false);
    await app.activate(first!.id);
    expect(app.split?.shown).toBe(true);
    await app.closeSplit();
    expect(app.split).toBeNull();
    expect(app.activeTab?.id).toBe(first!.id);
  });

  it("an applet beside a page is a pane: the bars stay and it has no Back button", async () => {
    const { app } = await started({ device: "iPad", paired: true });
    await app.setPageLayout("standard");
    expect(app.canOpenAppletBeside("lara")).toBe(true);
    await app.openAppletBeside("lara");
    expect(app.split?.shown).toBe(true);
    expect(app.frontApplet).toBeNull();
    expect(app.navigationShown).toBe(true);
    expect(app.canOpenAppletBeside("lara")).toBe(false);
    // Alone again, it takes the whole screen.
    await app.closeSplit();
    expect(app.frontApplet).toBe("lara");
    expect(app.navigationShown).toBe(false);
  });

  it("closing a pane leaves the pane beside it in front", async () => {
    const { app } = await started({ device: "iPad" });
    const [first, second] = app.state.tabs;
    await app.openBeside(second!.id);
    await app.closeTab(second!.id);
    expect(app.split).toBeNull();
    expect(app.activeTab?.id).toBe(first!.id);
  });

  it("opens up to four panes beside and below; Close pane keeps the tab", async () => {
    const { app, transport } = await started({ device: "iPad" });
    await transport.invoke("tab_open", { url: "https://e.test/", private: false });
    const [first, second, third, fourth, fifth] = app.state.tabs;
    await app.activate(first!.id);
    await app.openBeside(second!.id);
    expect(app.canOpenBelow(third!.id)).toBe(true);
    await app.openBelow(third!.id);
    await app.openBeside(fourth!.id);
    expect(app.split?.panes).toHaveLength(4);
    // Four is the most: native offers no room, so neither item shows.
    expect(app.splitRoom).toEqual({ beside: false, below: false });
    expect(app.canOpenBeside(fifth!.id)).toBe(false);
    expect(app.canOpenBelow(fifth!.id)).toBe(false);
    // A pane already beside the one in front is not offered again.
    expect(app.canOpenBeside(first!.id)).toBe(false);
    await app.closePane(fourth!.id);
    expect(app.split?.panes).toEqual([first!.id, second!.id, third!.id]);
    expect(app.state.tabs.some((tab) => tab.id === fourth!.id)).toBe(true);
    expect(app.splitRoom.beside).toBe(true);
  });

  it("an iPhone never splits, and a refusal says native's words", async () => {
    const { app } = await started({ device: "iPhone" });
    expect(app.canSplit).toBe(false);
    expect(app.canOpenBeside(app.state.tabs[1]!.id)).toBe(false);
    await app.openBeside(app.state.tabs[1]!.id);
    expect(app.split).toBeNull();
    expect(app.notice).toBe("Only an iPad shows two pages side by side.");
  });
});

describe("HistoryModel", () => {
  it("pages newest first without repeating a visit", async () => {
    const transport = createMockTransport({ now: () => 1_700_000_000 });
    const model = new HistoryModel(transport);
    await model.reload("");
    expect(model.entries).toHaveLength(40);
    expect(model.done).toBe(true);
    const ids = model.entries.map((entry) => entry.id);
    expect([...ids].sort((a, b) => b - a)).toEqual(ids);
  });

  it("drops a slower search that a newer one replaced", async () => {
    const transport = createMockTransport();
    const original = transport.invoke.bind(transport);
    transport.invoke = async (command, args) => {
      if (command === "history_search" && (args as { query: string }).query === "slow")
        await new Promise((resolve) => setTimeout(resolve, 20));
      return original(command, args);
    };
    const model = new HistoryModel(transport);
    const slow = model.reload("slow");
    await model.reload("rust");
    await slow;
    expect(model.query).toBe("rust");
    expect(model.entries.every((entry) => /rust/iu.test(entry.title + entry.url))).toBe(true);
    expect(model.entries.length).toBeGreaterThan(0);
  });

  it("forgets a page and clears a span", async () => {
    const transport = createMockTransport({ now: () => 1_700_000_000 });
    const model = new HistoryModel(transport);
    await model.reload("");
    const url = model.entries[0]!.url;
    expect(await model.forget(url)).toBe(true);
    expect(model.entries.some((entry) => entry.url === url)).toBe(false);
    expect(await model.clear("all", 1_700_000_000)).toBe(true);
    expect(model.entries).toEqual([]);
    expect(transport.calls.find((call) => call.command === "history_clear")?.args).toEqual({
      start: 0,
      end: 1_700_000_001,
    });
  });

  it("keeps the list when native refuses to forget", async () => {
    const transport = createMockTransport();
    const model = new HistoryModel(transport);
    await model.reload("");
    const before = model.entries.length;
    transport.failNext("history_forget");
    expect(await model.forget(model.entries[0]!.url)).toBe(false);
    expect(model.entries).toHaveLength(before);
  });
});

describe("sign-ins per space", () => {
  const tabSpace = (app: MobileController, id: string) =>
    app.library.tabSpaces[id] ?? app.library.currentSpaceId;

  it("asks before a tab moves to a space with other sign-ins, and moves it once agreed", async () => {
    const { app, transport } = await started({ paired: true });
    transport.remote((library) => {
      library.spaces[1]!.login = "logins-bank";
    });
    const tab = app.state.tabs[0]!.id;
    expect(tabSpace(app, tab)).toBe("space-work");
    app.startMove({ kind: "tab", id: tab });
    await app.moveTo("space-home");
    expect(app.sheet).toBe("ask");
    expect(app.ask).toEqual({
      kind: "moveTab",
      tabId: tab,
      ask: { spaceId: "space-home", spaceName: "Home", tabs: 1 },
    });
    expect(tabSpace(app, tab)).toBe("space-work");
    // Cancel: nothing moves.
    app.close();
    expect(app.ask).toBeNull();
    expect(app.sheet).toBeNull();
    expect(tabSpace(app, tab)).toBe("space-work");
    // Agreed: moved, with the question answered.
    app.startMove({ kind: "tab", id: tab });
    await app.moveTo("space-home");
    await app.confirmAsk();
    expect(app.sheet).toBeNull();
    expect(tabSpace(app, tab)).toBe("space-home");
    const moves = transport.calls
      .filter((call) => call.command === "library")
      .map((call) => (call.args as { command: { kind: string; confirmed?: boolean } }).command)
      .filter((command) => command.kind === "moveTab");
    expect(moves.map((command) => command.confirmed)).toEqual([false, false, true]);
  });

  it("moves at once between spaces with the same sign-ins", async () => {
    const { app } = await started({ paired: true });
    const tab = app.state.tabs[0]!.id;
    app.startMove({ kind: "tab", id: tab });
    await app.moveTo("space-home");
    expect(app.sheet).toBeNull();
    expect(app.ask).toBeNull();
    expect(tabSpace(app, tab)).toBe("space-home");
  });

  it("asks before a space with open tabs takes other sign-ins; the editor waits for the answer", async () => {
    const { app, transport } = await started({ paired: true });
    app.editSpace("space-work");
    expect(await app.saveSpace("Work", { icon: { symbol: 1 }, color: 1 }, "logins-bank")).toBe(
      false,
    );
    expect(app.sheet).toBe("ask");
    expect(app.ask?.kind).toBe("spaceLogin");
    expect(transport.library().spaces[0]!.login).toBeUndefined();
    // Cancel goes back to the editor, nothing changed.
    app.close();
    expect(app.sheet).toBe("space");
    expect(await app.saveSpace("Work", { icon: { symbol: 1 }, color: 1 }, "logins-bank")).toBe(
      false,
    );
    await app.confirmAsk();
    expect(app.sheet).toBeNull();
    expect(transport.library().spaces[0]!.login).toBe("logins-bank");
    // An empty space takes them at once.
    app.editSpace("space-home");
    for (const tab of app.state.tabs.filter((each) => tabSpace(app, each.id) === "space-home"))
      await app.closeTab(tab.id);
    expect(await app.saveSpace("Home", { icon: { symbol: 2 }, color: 5 }, "logins-bank")).toBe(
      true,
    );
    expect(app.sheet).toBeNull();
    expect(transport.library().spaces[1]!.login).toBe("logins-bank");
  });

  it("makes sets natively, and asks before deleting one no space uses", async () => {
    const { app, transport } = await started({ paired: true });
    const id = await app.createLoginSet("Travel");
    expect(id).toMatch(/^logins-/u);
    expect(app.library.logins?.map((set) => set.name)).toEqual(["Bank", "Travel"]);
    expect(await app.renameLoginSet(id!, "Trips")).toBe(true);
    expect(app.library.logins?.[1]?.name).toBe("Trips");
    // A set in use is not offered for deletion.
    transport.remote((library) => {
      library.spaces[0]!.login = "logins-bank";
    });
    app.askDeleteLoginSet("logins-bank");
    expect(app.sheet).toBeNull();
    app.askDeleteLoginSet(id!);
    expect(app.sheet).toBe("ask");
    expect(app.ask).toEqual({ kind: "deleteLogins", id, name: "Trips" });
    await app.confirmAsk();
    expect(app.library.logins?.map((set) => set.name)).toEqual(["Bank"]);
  });

  it("offers no sign-ins before linking", async () => {
    const { app } = await started();
    expect(app.library.takesLogins).toBeFalsy();
    expect(await app.createLoginSet("Bank")).toBeNull();
    expect(app.notice).toMatch(/does not offer sign-ins/u);
  });
});
