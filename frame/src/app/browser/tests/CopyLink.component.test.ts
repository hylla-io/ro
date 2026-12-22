import "$styles/global.css";
import { afterEach, expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { emitNativeEvent } from "$shared/testing/native-events";
import { tabFixture, revision, spaceFixture } from "$shared/testing/fixtures";
import { uiCommands } from "$domain/ui-commands";
import { tabs } from "$domain/tabs";
import { surface } from "$domain/surface";
import * as notices from "$session/notice.svelte";
import Shell from "../Shell.svelte";

// Copy Link in a tab's menu and the Copy Link command copy the address
// without its tracking codes; the tab menu's second item keeps them. Native
// decides what the codes are; the menu shows the second item only when
// Copy Link would take some out.

const TRACKED = "https://shop.example/b?utm_source=x&id=7";
const CLEAN = "https://shop.example/b?id=7";

const native = vi.hoisted(() => ({
  menu: vi.fn(async (..._args: unknown[]) => true),
  clean: vi.fn(async (url: string) => ({ clean: url, changed: false })),
}));
vi.mock("../WorkWorkspace.svelte", async () => await import("./StageStub.svelte"));
vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings({
    pagePermissionCardHost: async () => {},
    tabsBootstrap: async () => {},
    tabMenuPopup: native.menu as never,
    chromeModal: async () => {},
    linkClean: native.clean,
  });
});

const written: string[] = [];
afterEach(() => {
  const notice = notices.notice();
  if (notice) notices.dismiss(notice.id);
  uiCommands.dispose();
  surface.dispose();
  tabs.dispose();
  written.length = 0;
  vi.clearAllMocks();
});

let version = 0;
async function mountShell() {
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText: async (text: string) => void written.push(text) },
  });
  native.clean.mockImplementation(async (url: string) =>
    url === TRACKED ? { clean: CLEAN, changed: true } : { clean: url, changed: false },
  );
  await uiCommands.init();
  await surface.init();
  await tabs.init();
  const tracked = tabFixture({ id: "tracked", url: TRACKED });
  const plain = tabFixture({ id: "plain", url: "https://second.example/doc" });
  emitNativeEvent("itemsChanged", {
    projection_revision: revision(++version),
    profile: { id: "first", name: "first", kind: "default" },
    spaces: [spaceFixture("space", "Home")],
    active_space_id: "space",
    nodes: [],
    tabs: [tracked, plain],
    active: tracked.id,
    split_group: null,
    login_sets: [],
    login_sets_available: true,
    protection_available: true,
    store_ask: null,
  });
  await render(Shell);
}

const contextOf = (call: unknown[] | undefined) =>
  (call?.[3] as { has_codes: boolean } | undefined)?.has_codes;

test("a tab's menu offers the address with tracking codes only when it has some", async () => {
  await mountShell();
  tabs.openTabMenu("tracked", 0, 0);
  await vi.waitFor(() => expect(native.menu).toHaveBeenCalledTimes(1));
  expect(contextOf(native.menu.mock.calls[0])).toBe(true);
  expect(native.clean).toHaveBeenCalledWith(TRACKED);

  tabs.openTabMenu("plain", 0, 0);
  await vi.waitFor(() => expect(native.menu).toHaveBeenCalledTimes(2));
  expect(contextOf(native.menu.mock.calls[1])).toBe(false);
});

test("Copy Link in a tab's menu copies the clean address, and the second item the whole one", async () => {
  await mountShell();
  tabs.openTabMenu("tracked", 0, 0);
  emitNativeEvent("uiCommand", "tab.copyLink");
  await vi.waitFor(() => expect(written).toEqual([CLEAN]));
  await expect.poll(() => notices.notice()?.text).toBe("Link copied");

  tabs.openTabMenu("tracked", 0, 0);
  emitNativeEvent("uiCommand", "tab.copyLinkWithCodes");
  await vi.waitFor(() => expect(written).toEqual([CLEAN, TRACKED]));
});

test("the Copy Link command copies the page in front without its tracking codes", async () => {
  await mountShell();
  emitNativeEvent("uiCommand", "page.copyLink");
  await vi.waitFor(() => expect(written).toEqual([CLEAN]));
});
