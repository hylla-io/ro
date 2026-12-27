/**
 * ro on the Mac, on the fake native side in mac-bindings.ts and mac-world.ts. Two screens, both ro's real components:
 * Settings (the navigation and the pages, as the frame's own look bench lays them out), and the browser window's
 * column with its room chip, whose panel holds the room list and Edit Room, beside a page. Over them, ro's report
 * sheet and the question before a room's sign-ins change. The stage switches screens through window.__mac.show; each
 * keeps its state while the other shows. The page itself is a stand-in (native draws it in the app), and so is the
 * Control-Command-R shortcut (native's menu sends it). Runs in the browser.
 */
import "$styles/global.css";
import { flushSync, mount, tick, unmount } from "svelte";
import Settings from "$features/settings/components/Settings.svelte";
import SettingsNavigation from "$features/settings/components/SettingsNavigation.svelte";
import * as settings from "$features/settings/lib/settings-state.svelte";
import SpaceBar from "$features/tabs/components/SpaceBar.svelte";
import StoreAskDialog from "$features/tabs/components/StoreAskDialog.svelte";
import NotPrivate from "$features/tabs/components/NotPrivate.svelte";
import ReportDialog from "$features/report/components/ReportDialog.svelte";
import { reportRequest } from "$features/report";
import { devices } from "$domain/devices";
import { preferences } from "$domain/preferences";
import { PROFILE } from "./mac-world.ts";
import { tabs } from "$domain/tabs";
import type { TabFailure, TabView } from "$shared/ipc/bindings";
import { step } from "./mac-work.ts";

export type MacView =
  | { readonly screen: "settings"; readonly section: Parameters<typeof settings.select>[0] }
  | { readonly screen: "browser"; readonly page?: "plain" | "not-private" }
  | { readonly screen: "work" };

const byId = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;

/**
 * The Mac's clipboard: what ro copies (a report's picture) stays here, as it would on the Mac's pasteboard. A
 * headless browser has no clipboard a page may write to.
 */
const copied: unknown[] = [];
Object.defineProperty(navigator, "clipboard", {
  configurable: true,
  value: {
    write: async (items: unknown[]) => void copied.push(...items),
    writeText: async (text: string) => void copied.push(text),
    read: async () => copied.slice(-1),
    readText: async () => String(copied.at(-1) ?? ""),
  },
});

/** The page a tab shows: native draws it in the app; here a plain stand-in, or ro's notice before a page without https. */
const HTTP_URL = "http://old-forum.example/";
let notice: ReturnType<typeof mount> | null = null;
function showPage(kind: "plain" | "not-private" | "http"): void {
  const web = byId("web");
  if (notice !== null) {
    void unmount(notice);
    notice = null;
  }
  web.replaceChildren();
  if (kind === "not-private") {
    const tab = { id: "tab-forum", projection_revision: "1".padStart(32, "0"), title: "old-forum.example", url: HTTP_URL, loading: false, can_go_back: true, can_go_forward: false, icon: null } as TabView;
    const failure: TabFailure = { url: HTTP_URL, reason: "insecure" };
    notice = mount(NotPrivate, { target: web, props: { tab, failure } });
    return;
  }
  const lines = Array.from({ length: 10 }, (_, at) => {
    const line = document.createElement("div");
    line.className = "line";
    line.style.width = 92 - ((at * 37) % 45) + "%";
    return line;
  });
  const heading = document.createElement("div");
  heading.className = "title";
  heading.textContent = kind === "http" ? "old-forum.example" : "news.example";
  web.append(heading, ...lines);
}
window.addEventListener("tut:page", (event) => showPage((event as CustomEvent<string>).detail === "anyway" ? "http" : "plain"));

/** The shortcut native's menu gives Report a fault on a Mac: Control-Command-R. */
window.addEventListener("keydown", (event) => {
  if (event.ctrlKey && event.metaKey && !event.altKey && event.key.toLowerCase() === "r") {
    event.preventDefault();
    reportRequest.ask("fault");
  }
});

/** Work in the room Work, with an empty canvas: ro's real one, loaded when a tutorial first shows it. */
let workMounted = false;
async function mountWork(): Promise<void> {
  if (workMounted) return;
  workMounted = true;
  const [{ default: Workspace }, { WorkEnvironmentSession }] = await Promise.all([
    import("$features/work/components/WorkEnvironmentWorkspace.svelte"),
    import("$domain/work-environment"),
  ]);
  const session = new WorkEnvironmentSession(PROFILE.id, "room-work");
  session.snapshot = {
    version: 1,
    id: "00000000000000000000000003",
    profile: PROFILE.id,
    space: "room-work",
    title: "Trip",
    lifecycle: "active",
    revision: "1",
    elements: [],
    areas: [],
    view: { revision: "1", x: 0, y: 0, zoom_milli: 1000, placements: [] },
  };
  session.selected = session.snapshot.id;
  mount(Workspace, { target: byId("work"), props: { session, tabs: [], spaceName: "Work", aiEnabled: true, onopen: () => undefined, onnewtab: () => undefined } });
}

async function show(view: MacView): Promise<void> {
  byId("settings-screen").hidden = view.screen !== "settings";
  byId("browser-screen").hidden = view.screen !== "browser";
  byId("work-screen").hidden = view.screen !== "work";
  if (view.screen === "work") await mountWork();
  if (view.screen === "settings") settings.select(view.section);
  else if (view.screen === "browser" && view.page !== undefined) showPage(view.page);
  flushSync();
  await tick();
}

const root = document.documentElement;
root.dataset.theme = "light";
void preferences.init();
void tabs.init();
devices.watch();
settings.select("sync");
mount(SettingsNavigation, { target: byId("side") });
mount(Settings, { target: byId("page") });
mount(SpaceBar, { target: byId("space-bar") });
showPage("plain");
mount(StoreAskDialog, { target: byId("dialogs") });
mount(ReportDialog, { target: byId("dialogs") });
flushSync();
(window as unknown as { __work: { step: typeof step } }).__work = { step };
(window as unknown as { __mac: { show: typeof show; copied: unknown[] } }).__mac = { show, copied };
root.dataset.ready = "1";
