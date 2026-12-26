import type {
  BlockerStatus,
  AppletInfo,
  Args,
  ConnectionInfo,
  ChromeCommand,
  Command,
  DeleteWarning,
  HistoryEntry,
  GroupMoved,
  GroupSplit,
  HouseholdDevice,
  ItemView,
  LibraryCommand,
  LibraryReply,
  LibraryState,
  PageIcon,
  PageLayout,
  Reply,
  SpaceView,
  State,
  Tab,
  TabPreview,
  Transport,
  TrashView,
} from "./ipc";
import {
  DEFAULT_REQUEST_CAP,
  DEFAULT_TOKEN_CAP,
  MAX_REQUEST_CAP,
  MAX_TOKEN_CAP,
  isAppletUrl,
  isConnectionBase,
  isConnectionName,
} from "./model/applets";
import { hostOf, looksLikeAddress } from "./model/format";
import { appDefaults, isOn, STRICT_COVERS } from "./model/protection";
import { isPairingLink } from "./model/pairing";

/*
 * An in-memory stand-in for the ro-mobile crate, for the browser
 * preview (vite --mode mock) and the unit tests. Production builds never
 * include it: the entry reaches it only behind a build-time constant, and
 * vite.mobile.config.ts fails a production build that contains it.
 */

export type MockOptions = {
  paired?: boolean;
  /** Every device of the household, as a Mac that shares it sends them. */
  household?: HouseholdDevice[];
  /** The paired Mac is now in another group, as native says it. */
  groupChanged?: boolean;
  /** Another computer is the group's first one now, as native says it. */
  moved?: GroupMoved;
  /** Two computers say that they are first; the code "made-up-code" chooses the other. */
  split?: GroupSplit;
  /** The Mac answers and does not prove that it is still first. */
  unproven?: boolean;
  /** An older ro moved the group. */
  movedByOlder?: boolean;
  empty?: boolean;
  /** Milliseconds a navigation stays loading; 0 settles at once. */
  loadMs?: number;
  /** Seconds since the epoch, for deterministic tests. */
  now?: () => number;
  /** What the device says it is, as native reads it ("iPhone", "iPad"). */
  device?: string;
  /** Where ad and tracker blocking stands at launch; ready when absent. */
  blocker?: BlockerStatus;
  /** Where native puts each pane, from the page slot's rect; even columns when absent. */
  paneRects?: (
    page: DOMRect,
    panes: string[],
  ) => Array<{
    id: string;
    x: number;
    y: number;
    width: number;
    height: number;
  }>;
  onLayout?: (layout: PageLayout) => void;
};

export type MockTransport = Transport & {
  /** Every command received, in order, with its arguments. */
  calls: Array<{ command: Command; args: unknown }>;
  /** Makes the next call to a command fail. */
  failNext(command: Command): void;
  /** Sends the current state as native would after a change. */
  emit(): void;
  /** The spaces as native holds them now. */
  library(): LibraryState;
  /** Changes the spaces as another device would, then sends them. */
  remote(change: (library: LibraryState) => void): void;
  /** Sends a notice as native would, as after a pairing confirmed natively. */
  notify(message: string): void;
  /** The Mac approves the pairing that waits, as native reports it. */
  approve(): void;
  /** The pairing that waits ends unapproved, with native's words. */
  endPairing(message: string): void;
  /** Sends a request as native would, as for Command-L on a page. */
  command(command: ChromeCommand): void;
  snapshot(): State;
  /** Captures a tab's page as native does when it leaves the screen, then sends it. */
  capture(id: string): void;
  /** Sends a preview event as native would, whatever it carries. */
  preview(preview: TabPreview): void;
};

/** Seeded sites' icons: plain marks in each site's colour, as a page would decode them. */
const ICON_COLOURS: Array<[string, [number, number, number]]> = [
  ["https://news.ycombinator.com", [255, 102, 0]],
  ["https://github.com", [24, 23, 23]],
  ["https://developer.apple.com", [0, 113, 227]],
  ["https://www.theverge.com", [229, 18, 127]],
  ["https://doc.rust-lang.org", [206, 66, 43]],
];

/** One fixed 32x32 RGBA raster, base64: a rounded square of one colour. */
function rasterOf([red, green, blue]: [number, number, number]): string {
  let binary = "";
  for (let y = 0; y < 32; y += 1)
    for (let x = 0; x < 32; x += 1) {
      const corner = Math.min(x, 31 - x) + Math.min(y, 31 - y) < 4;
      binary += String.fromCharCode(red, green, blue, corner ? 0 : 255);
    }
  return btoa(binary);
}

const SEED_ICONS: PageIcon[] = ICON_COLOURS.map(([origin, colour]) => ({
  origin,
  revision: `${origin}#1`,
  rgba: rasterOf(colour),
}));

/** A page's top as a small JPEG, drawn: its title over lines of text. */
function pictureOf(tab: Tab): string | null {
  if (typeof document === "undefined") return null;
  const canvas = document.createElement("canvas");
  canvas.width = 180;
  canvas.height = 135;
  const context = canvas.getContext("2d");
  if (!context) return null;
  context.fillStyle = "#f4f4f5";
  context.fillRect(0, 0, 180, 135);
  context.fillStyle = "#18181b";
  context.font = "600 13px -apple-system, system-ui, sans-serif";
  context.fillText(tab.title.slice(0, 24), 10, 22);
  context.fillStyle = "#d4d4d8";
  for (let line = 0; line < 7; line += 1)
    context.fillRect(10, 36 + line * 13, 160 - ((line * 37) % 60), 6);
  const url = canvas.toDataURL("image/jpeg", 0.6);
  return url.startsWith("data:image/jpeg;base64,") ? url : null;
}

const SEED: Array<[string, string]> = [
  ["https://news.ycombinator.com/", "Hacker News"],
  ["https://en.wikipedia.org/wiki/Arc_(web_browser)", "Arc (web browser) - Wikipedia"],
  [
    "https://github.com/tauri-apps/tauri",
    "tauri-apps/tauri: Build smaller, faster, and more secure desktop and mobile applications",
  ],
  [
    "https://developer.apple.com/documentation/webkit/wkwebview",
    "WKWebView | Apple Developer Documentation",
  ],
  ["https://www.theverge.com/", "The Verge"],
  ["https://tailscale.com/kb/1017/install", "Install Tailscale · Tailscale Docs"],
  ["https://svelte.dev/docs/svelte/overview", "Overview • Svelte Docs"],
  ["https://doc.rust-lang.org/book/", "The Rust Programming Language"],
];

/** The preview applet's own icon, as native gives one: a data: URL of an SVG. */
const APPLET_ICON = `data:image/svg+xml;base64,${btoa(
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect width="24" height="24" rx="6" fill="#4f7cff"/><path d="M7 6v12h10" stroke="#fff" stroke-width="2.5" fill="none"/></svg>',
)}`;

const APPLET: AppletInfo = {
  name: "lara",
  server: "mac.tail1234.ts.net",
  lastSyncAt: null,
  lastError: null,
  pendingEntries: 2,
  pendingBlobs: 0,
  syncing: false,
  ready: true,
  iconChoice: null,
  iconHash: "lara-icon-1",
};

const item = (id: string, url: string, title: string): ItemView => ({
  id,
  url,
  title,
  pending: false,
});

/** The spaces of a linked Mac: two spaces, Essentials, a kept page, the Mac and an iPad. */
function linkedLibrary(now: number): LibraryState {
  return {
    spaces: [
      {
        id: "space-work",
        name: "Work",
        look: { icon: { symbol: 1 }, color: 1 },
        essentials: [
          item("item-mail", "https://mail.proton.me/", "Proton Mail"),
          item("item-cal", "https://calendar.google.com/", "Calendar"),
          item("item-linear", "https://linear.app/", "Linear"),
        ],
        pinned: [item("item-notes", "https://github.com/notifications", "Notifications · GitHub")],
        tabCount: 0,
      },
      {
        id: "space-home",
        name: "Home",
        look: { icon: { symbol: 2 }, color: 5 },
        essentials: [item("item-news", "https://www.nytimes.com/", "The New York Times")],
        pinned: [],
        tabCount: 0,
      },
    ],
    currentSpaceId: "space-work",
    tabSpaces: {},
    tabItems: {},
    devices: [
      {
        id: "mac",
        name: "MacBook Pro",
        kind: "Mac",
        tabs: [
          {
            url: "https://tailscale.com/kb/1081/magicdns",
            title: "MagicDNS · Tailscale Docs",
            spaceId: "space-work",
            active: true,
          },
          {
            url: "https://docs.rs/tauri/latest/tauri/",
            title: "tauri - Rust",
            spaceId: "space-work",
            active: false,
          },
          {
            url: "https://www.bbc.co.uk/food",
            title: "BBC Food",
            spaceId: "space-home",
            active: false,
          },
        ],
      },
      {
        id: "ipad",
        name: "iPad",
        kind: "iPad",
        lastSeen: now - 600,
        tabs: [
          {
            url: "https://en.wikipedia.org/wiki/Kite",
            title: "Kite - Wikipedia",
            spaceId: "space-home",
            active: true,
          },
        ],
      },
    ],
    carefulDeletes: false,
    trash: [
      {
        id: 1,
        removedAt: now - 3_600,
        by: "MacBook Pro",
        kind: "item",
        name: "Team wiki",
        url: "https://wiki.example/",
        spaceName: "Work",
        count: 1,
      },
    ],
    sync: { pendingEdits: 0, macSupported: true, lastExchangeAt: now - 30 },
    takesLogins: true,
    logins: [{ id: "logins-bank", name: "Bank", spaceIds: [] }],
    protectionOptions: [
      "round_page_size",
      "strict",
      "tracking_codes",
      "cookie_banners",
      "https_warning",
      "forget_on_quit",
    ],
  };
}

/** A device that never linked: one space of its own. */
function localLibrary(): LibraryState {
  return {
    spaces: [{ id: "local", name: "Personal", look: {}, essentials: [], pinned: [], tabCount: 0 }],
    currentSpaceId: "local",
    tabSpaces: {},
    tabItems: {},
    devices: [],
    carefulDeletes: false,
    trash: [],
    sync: { pendingEdits: 0 },
  };
}

const copyOf = <T>(value: T): T =>
  value === undefined ? value : (JSON.parse(JSON.stringify(value)) as T);

export function createMockTransport(options: MockOptions = {}): MockTransport {
  const now = options.now ?? (() => Math.floor(Date.now() / 1000));
  const loadMs = options.loadMs ?? 0;
  const listeners = new Set<(state: State) => void>();
  const libraryListeners = new Set<(library: LibraryState) => void>();
  const noticeListeners = new Set<(message: string) => void>();
  const commandListeners = new Set<(command: ChromeCommand) => void>();
  const appletListeners = new Set<(applets: AppletInfo[]) => void>();
  const iconListeners = new Set<(icons: PageIcon[]) => void>();
  const previewListeners = new Set<(preview: TabPreview) => void>();
  /** Each tab's page as it last looked, never a private tab's. */
  const previews = new Map<string, string>();
  const sendPreview = (preview: TabPreview) => {
    for (const listener of previewListeners) listener({ ...preview });
  };
  /** As native: a tab's page is captured as it leaves the screen. */
  const capture = (id: string | null) => {
    const shown = id ? state.tabs.find((each) => each.id === id) : undefined;
    if (!shown || shown.private || !/^https?:/u.test(shown.url)) return;
    const image = pictureOf(shown);
    if (!image) return;
    previews.set(shown.id, image);
    sendPreview({ id: shown.id, image });
  };
  /** As native: the front tab leaves the screen when another comes, or a sheet covers it. */
  const leaving = (next: string | null) => {
    if (state.activeId !== next) capture(state.activeId);
  };
  let covered = false;
  const emitApplets = () => {
    const sent = applets.map((applet) => ({ ...applet }));
    for (const listener of appletListeners) listener(sent);
  };
  const calls: MockTransport["calls"] = [];
  const failing = new Set<Command>();
  const applets: AppletInfo[] = options.paired ? [{ ...APPLET }] : [];
  /** Each applet's connections; the preview keeps only whether a key was given. */
  const connections = new Map<string, Array<ConnectionInfo & { keyed: boolean }>>();
  /** The preview's use today: none, so the caps show against 0. */
  const nextMidnight = () => {
    const at = new Date();
    at.setHours(24, 0, 0, 0);
    return at.getTime();
  };
  const connectionList = (applet: string): ConnectionInfo[] =>
    (connections.get(applet) ?? []).map(({ name, base, tokenCap, requestCap }) => ({
      name,
      base,
      tokenCap,
      requestCap,
      usage: {
        tokensToday: 0,
        requestsToday: 0,
        tokenCap,
        requestCap,
        resetsAt: nextMidnight(),
      },
    }));
  let nextTab = 1;
  let nextVisit = 1;
  const tab = (url: string, title: string, extra: Partial<Tab> = {}): Tab => ({
    id: `tab-${nextTab++}`,
    url,
    title,
    loading: false,
    progress: 1,
    canGoBack: false,
    canGoForward: false,
    private: false,
    ...extra,
  });
  const state: State = {
    tabs: options.empty
      ? []
      : SEED.slice(0, 4).map(([url, title], at) => tab(url, title, { canGoBack: at === 0 })),
    activeId: null,
    sync: options.paired
      ? {
          paired: true,
          enabled: true,
          lastSyncAt: now() - 240,
          macName: "MacBook Pro",
          ...(options.household ? { household: options.household } : {}),
          ...(options.groupChanged ? { groupChanged: true } : {}),
          ...(options.moved ? { moved: options.moved } : {}),
          ...(options.split ? { split: options.split } : {}),
          ...(options.unproven ? { unproven: true } : {}),
          ...(options.movedByOlder ? { movedByOlder: true } : {}),
        }
      : { paired: false, enabled: false },
    settings: {
      searchEngine: "duckduckgo",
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
    navigation: false,
    ...(options.device ? { device: options.device, deviceName: options.device } : {}),
    ...(options.blocker ? { blocker: options.blocker } : {}),
  };
  state.activeId = state.tabs[0]?.id ?? null;
  const library: LibraryState = options.paired ? linkedLibrary(now()) : localLibrary();
  /** What each record of a delete puts back. */
  const removed = new Map<
    number,
    | { kind: "space"; space: SpaceView; at: number }
    | { kind: "item"; spaceId: string; shelf: "essentials" | "pinned"; item: ItemView }
  >();
  let nextItem = 1;
  let nextRecord = 100;
  const history: HistoryEntry[] = options.empty
    ? []
    : Array.from({ length: 40 }, (_, at) => {
        const [url, title] = SEED[at % SEED.length]!;
        return { id: 0, url, title, visitedAt: now() - at * 3_100 - (at > 20 ? 86_400 : 0) };
      })
        .reverse()
        .map((entry) => ({ ...entry, id: nextVisit++ }))
        .reverse();

  const spaceOf = (id: string) => library.tabSpaces[id] ?? library.currentSpaceId ?? "";
  /** Hosts opened anyway, by room, as native keeps them until the app closes. */
  const openedAnyway = new Set<string>();
  /** The page each tab showed before its notice, to go back to. */
  const shownBefore = new Map<string, string>();
  /** A rough stand-in for native's rule: plain http to a public name. */
  const warnsWithoutHttps = (id: string, url: string) => {
    if (!url.startsWith("http://")) return false;
    const host = hostOf(url);
    if (/^(localhost|127\.|10\.|192\.168\.|100\.)|\.(local|ts\.net)$|^[^.]+$/u.test(host))
      return false;
    if (openedAnyway.has(`${spaceOf(id)} ${host}`)) return false;
    const room = library.spaces.find((space) => space.id === spaceOf(id));
    return room?.effective?.https_warning ?? state.settings.httpsWarning ?? false;
  };
  const findItem = (id: string) => {
    for (const space of library.spaces)
      for (const shelf of ["essentials", "pinned"] as const) {
        const at = space[shelf].findIndex((each) => each.id === id);
        if (at >= 0) return { space, shelf, at, item: space[shelf][at]! };
      }
    return null;
  };
  /** As native: new tabs go to the space shown, closed ones leave, the space shown follows the tab in front. */
  const settleLibrary = () => {
    // As native: an applet's tab is in no space.
    const browsing = state.tabs.filter((tab) => !isAppletUrl(tab.url));
    const ids = new Set(browsing.map((tab) => tab.id));
    for (const id of Object.keys(library.tabSpaces)) if (!ids.has(id)) delete library.tabSpaces[id];
    for (const id of Object.keys(library.tabItems))
      if (!ids.has(id) || !findItem(library.tabItems[id]!)) delete library.tabItems[id];
    const known = new Set(library.spaces.map((space) => space.id));
    if (!library.currentSpaceId || !known.has(library.currentSpaceId))
      library.currentSpaceId = library.spaces[0]?.id ?? null;
    for (const tab of browsing)
      if (!library.tabSpaces[tab.id] || !known.has(library.tabSpaces[tab.id]!))
        library.tabSpaces[tab.id] = library.currentSpaceId ?? "";
    if (state.activeId && ids.has(state.activeId)) library.currentSpaceId = spaceOf(state.activeId);
    for (const space of library.spaces)
      space.tabCount = browsing.filter((tab) => spaceOf(tab.id) === space.id).length;
    for (const set of library.logins ?? [])
      set.spaceIds = library.spaces
        .filter((space) => space.login === set.id)
        .map((space) => space.id);
    // As native's resolve: the room's choice over the app setting; strict
    // turns on what it covers.
    const defaults = appDefaults(state.settings);
    for (const space of library.spaces) {
      const on = (option: keyof typeof defaults) =>
        isOn(space.protection?.[option], defaults[option]);
      const strict = on("strict");
      space.effective = {
        round_page_size: on("round_page_size"),
        strict,
        tracking_codes: on("tracking_codes"),
        cookie_banners: on("cookie_banners"),
        https_warning: on("https_warning"),
        referrer_cut: strict,
        gpc_forced: strict,
      };
      for (const option of STRICT_COVERS) if (strict) space.effective[option] = true;
    }
  };
  const emitLibrary = () => {
    settleLibrary();
    const sent = copyOf(library);
    for (const listener of libraryListeners) listener(sent);
  };
  const settleSplit = () => {
    // As native: the panes show while one of their tabs is in front; the
    // preview's window always holds them. Each shown pane's rect splits the
    // page area evenly, left to right; native lays out a tree.
    const split = state.split;
    if (split) {
      split.shown = !!state.activeId && split.panes.includes(state.activeId);
      const page =
        typeof document === "undefined"
          ? null
          : (document.querySelector(".mobile .page")?.getBoundingClientRect() ?? null);
      const width = page ? page.width / split.panes.length : 0;
      split.rects =
        split.shown && page && options.paneRects
          ? options.paneRects(page, split.panes)
          : split.shown && page
            ? split.panes.map((id, at) => ({
                id,
                x: page.left + at * width,
                y: page.top,
                width,
                height: page.height,
              }))
            : [];
    }
    // As native: room for one more pane on an iPad with a tab in front,
    // up to four.
    const room =
      (state.device ?? "").startsWith("iPad") &&
      !!state.activeId &&
      (!split?.shown || split.panes.length < 4);
    state.splitRoom = { beside: room, below: room };
  };
  const emit = () => {
    settleSplit();
    const sent = copyOf(state);
    for (const listener of listeners) listener(sent);
    emitLibrary();
  };
  settleLibrary();
  const find = (id: string) => {
    const found = state.tabs.find((item) => item.id === id);
    if (!found) throw new Error("no such tab");
    return found;
  };
  /** As native: `id` goes in a new pane after the tab in front, which keeps its pane, and takes the focus. */
  const openInSplit = (id: string) => {
    const focused = state.activeId;
    if (!focused || focused === id) throw new Error("no other page is in front to open it beside");
    const split = state.split;
    if (split?.panes.includes(focused)) {
      if (!split.panes.includes(id)) {
        if (split.panes.length >= 4) throw new Error("there is no room for another pane");
        split.panes.splice(split.panes.indexOf(focused) + 1, 0, id);
      }
    } else {
      state.split = { panes: [focused, id], shown: true };
    }
    state.activeId = id;
  };
  /** As native: tab `id`'s pane goes; the last pane left ends the split. Returns the pane that takes its room. */
  const takePane = (id: string): string | null => {
    const split = state.split;
    const at = split?.panes.indexOf(id) ?? -1;
    if (!split || at < 0) return null;
    split.panes.splice(at, 1);
    const heir = split.panes[at] ?? split.panes[at - 1] ?? null;
    if (split.panes.length < 2) state.split = null;
    return heir;
  };
  const resolve = (input: string) => {
    if (looksLikeAddress(input))
      return /^[a-z][a-z0-9+.-]*:\/\//iu.test(input) ? input : `https://${input}`;
    const words = encodeURIComponent(input);
    return state.settings.searchEngine === "google"
      ? `https://www.google.com/search?q=${words}`
      : `https://duckduckgo.com/?q=${words}`;
  };
  const settle = (target: Tab) => {
    const finish = () => {
      target.loading = false;
      target.progress = 1;
      if (!target.private)
        history.unshift({
          id: nextVisit++,
          url: target.url,
          title: target.title,
          visitedAt: now(),
        });
      emit();
    };
    if (loadMs > 0) setTimeout(finish, loadMs);
    else finish();
  };

  const warning = (command: LibraryCommand): DeleteWarning => {
    const paired = state.sync.paired;
    const devices = paired ? library.devices.map((device) => device.name) : [];
    const careful = library.carefulDeletes;
    if (command.kind === "checkDeleteSpace") {
      const space = library.spaces.find((each) => each.id === command.id);
      if (!space) throw new Error("that room no longer exists");
      const items = space.essentials.length + space.pinned.length;
      const tabsHere = state.tabs.filter((tab) => spaceOf(tab.id) === space.id).length;
      const refusal =
        library.spaces.length === 1
          ? "lastSpace"
          : careful && (items > 0 || tabsHere > 0)
            ? "notEmpty"
            : null;
      return {
        target: { kind: "space", id: space.id, name: space.name },
        refusal,
        spreads: paired && refusal === null,
        carefulDeletes: careful,
        devices,
        items,
        tabsHere,
        restoreDays: 30,
      };
    }
    if (command.kind !== "checkRemoveItem") throw new Error("not a check");
    const found = findItem(command.id);
    if (!found) throw new Error("that page is no longer kept");
    return {
      target: {
        kind: "item",
        id: found.item.id,
        title: found.item.title,
        url: found.item.url,
        shelf: found.shelf,
        spaceId: found.space.id,
        spaceName: found.space.name,
      },
      spreads: paired && !careful,
      carefulDeletes: careful,
      devices,
      items: 0,
      tabsHere: 0,
      restoreDays: 30,
    };
  };
  const record = (entry: Omit<TrashView, "id" | "removedAt" | "by">) => {
    const id = nextRecord++;
    if (state.sync.paired)
      library.trash.unshift({ ...entry, id, removedAt: now(), by: state.device ?? "iPhone" });
    return id;
  };
  const openTab = (url: string, title: string, space: string | null) => {
    const opened = tab(url, title);
    state.tabs.push(opened);
    state.activeId = opened.id;
    if (space) library.tabSpaces[opened.id] = space;
    return opened;
  };
  /** As native: the store a tab's page uses. */
  const storeOf = (tabId: string, spaceId: string) => {
    if (state.tabs.find((each) => each.id === tabId)?.private) return "private";
    return library.spaces.find((space) => space.id === spaceId)?.login ?? "main";
  };
  const findSet = (id: string) => {
    if (!library.takesLogins) throw new Error("your Mac does not offer sign-ins per room yet");
    const set = library.logins?.find((each) => each.id === id);
    if (!set) throw new Error("those sign-ins no longer exist");
    return set;
  };
  const runLibrary = (command: LibraryCommand): LibraryReply => {
    const done = (): LibraryReply => {
      emit();
      return { kind: "done" };
    };
    switch (command.kind) {
      case "state":
        settleLibrary();
        return { kind: "state", state: copyOf(library) };
      case "selectSpace": {
        if (!library.spaces.some((space) => space.id === command.id))
          throw new Error("that room no longer exists");
        library.currentSpaceId = command.id;
        const mates = state.tabs.filter((each) => spaceOf(each.id) === command.id);
        if (!mates.some((each) => each.id === state.activeId))
          state.activeId = mates.at(-1)?.id ?? null;
        return done();
      }
      case "createSpace": {
        if (!command.name.trim()) throw new Error("a room needs a name");
        if (command.login) findSet(command.login);
        const id = `space-${nextItem++}`;
        library.spaces.push({
          id,
          name: command.name.trim(),
          look: command.look ?? {},
          essentials: [],
          pinned: [],
          tabCount: 0,
          ...(command.login ? { login: command.login } : {}),
        });
        emit();
        return { kind: "created", id };
      }
      case "renameSpace":
      case "setSpaceLook": {
        const space = library.spaces.find((each) => each.id === command.id);
        if (!space) throw new Error("that room no longer exists");
        if (command.kind === "renameSpace") {
          if (!command.name.trim()) throw new Error("a room needs a name");
          space.name = command.name.trim();
        } else space.look = command.look;
        return done();
      }
      case "reorderSpace": {
        const at = library.spaces.findIndex((each) => each.id === command.id);
        if (at < 0) throw new Error("that room no longer exists");
        const [space] = library.spaces.splice(at, 1);
        const before = command.before
          ? library.spaces.findIndex((each) => each.id === command.before)
          : -1;
        library.spaces.splice(before < 0 ? library.spaces.length : before, 0, space!);
        return done();
      }
      case "checkDeleteSpace":
      case "checkRemoveItem":
        return { kind: "warning", warning: warning(command) };
      case "deleteSpace": {
        const check = warning({ kind: "checkDeleteSpace", id: command.id });
        if (check.refusal === "lastSpace") throw new Error("every device keeps at least one room");
        if (check.refusal) throw new Error("in careful mode only an empty room can be deleted");
        const at = library.spaces.findIndex((each) => each.id === command.id);
        const [space] = library.spaces.splice(at, 1);
        const id = record({
          kind: "space",
          name: space!.name,
          spaceName: space!.name,
          count: space!.essentials.length + space!.pinned.length,
        });
        removed.set(id, { kind: "space", space: space!, at });
        for (const each of state.tabs.filter((tab) => spaceOf(tab.id) === command.id))
          handlers.tab_close({ id: each.id });
        return done();
      }
      case "addItem": {
        const spaceId = command.spaceId ?? library.currentSpaceId;
        const space = library.spaces.find((each) => each.id === spaceId);
        if (!space) throw new Error("that room no longer exists");
        if (!/^https?:/u.test(command.url)) throw new Error("only web pages can be kept");
        let kept = space[command.shelf].find((each) => each.url === command.url);
        if (!kept) {
          kept = {
            ...item(`item-${nextItem++}`, command.url, command.title),
            pending: state.sync.paired,
          };
          space[command.shelf].push(kept);
        }
        if (command.tabId) {
          library.tabItems[command.tabId] = kept.id;
          library.tabSpaces[command.tabId] = space.id;
        }
        emit();
        return { kind: "created", id: kept.id };
      }
      case "moveItem": {
        const found = findItem(command.id);
        const to = library.spaces.find((each) => each.id === command.spaceId);
        if (!found || !to) throw new Error("that page is no longer kept");
        found.space[found.shelf].splice(found.at, 1);
        to[command.shelf].push(found.item);
        return done();
      }
      case "unkeepItem":
      case "removeItem": {
        const found = findItem(command.id);
        if (!found) throw new Error("that page is no longer kept");
        found.space[found.shelf].splice(found.at, 1);
        if (command.kind === "removeItem") {
          const id = record({
            kind: "item",
            name: found.item.title || found.item.url,
            url: found.item.url,
            spaceName: found.space.name,
            count: 1,
          });
          removed.set(id, {
            kind: "item",
            spaceId: found.space.id,
            shelf: found.shelf,
            item: found.item,
          });
        }
        return done();
      }
      case "openItem": {
        const found = findItem(command.id);
        if (!found) throw new Error("that page is no longer kept");
        const bound = Object.entries(library.tabItems).find(([, id]) => id === command.id)?.[0];
        if (bound) state.activeId = bound;
        else
          library.tabItems[openTab(found.item.url, found.item.title, found.space.id).id] =
            command.id;
        library.currentSpaceId = found.space.id;
        return done();
      }
      case "moveTab": {
        if (!state.tabs.some((each) => each.id === command.tabId))
          throw new Error("that tab is closed");
        const to = library.spaces.find((each) => each.id === command.spaceId);
        if (!to) throw new Error("that room no longer exists");
        const before = storeOf(command.tabId, spaceOf(command.tabId));
        if (before !== storeOf(command.tabId, to.id) && !command.confirmed)
          return { kind: "asksReload", ask: { spaceId: to.id, spaceName: to.name, tabs: 1 } };
        library.tabSpaces[command.tabId] = command.spaceId;
        return done();
      }
      case "useMainSignIns": {
        if (!library.waitingTabs?.includes(command.tabId))
          throw new Error("that tab does not wait for sign-ins");
        const space = library.spaces.find((each) => each.id === spaceOf(command.tabId));
        if (!space) throw new Error("that room no longer exists");
        const tabs = library.waitingTabs.filter((tab) => spaceOf(tab) === space.id);
        if (!command.confirmed)
          return {
            kind: "asksReload",
            ask: { spaceId: space.id, spaceName: space.name, tabs: tabs.length },
          };
        library.waitingTabs = library.waitingTabs.filter((tab) => !tabs.includes(tab));
        return done();
      }
      case "setSpaceLogin": {
        const space = library.spaces.find((each) => each.id === command.id);
        if (!space) throw new Error("that room no longer exists");
        if (command.login) findSet(command.login);
        else if (!library.takesLogins)
          throw new Error("your Mac does not offer sign-ins per room yet");
        if ((space.login ?? null) === command.login) return { kind: "unchanged" };
        const tabs = state.tabs.filter((tab) => !tab.private && spaceOf(tab.id) === space.id);
        if (tabs.length && !command.confirmed)
          return {
            kind: "asksReload",
            ask: { spaceId: space.id, spaceName: space.name, tabs: tabs.length },
          };
        if (command.login) space.login = command.login;
        else delete space.login;
        return done();
      }
      case "setSpaceProtection": {
        const space = library.spaces.find((each) => each.id === command.id);
        if (!space) throw new Error("that room no longer exists");
        if (!library.protectionOptions?.includes(command.option))
          throw new Error("your Mac does not offer privacy settings per room yet; update ro there");
        if ((space.protection?.[command.option] ?? "inherit") === command.choice)
          return { kind: "unchanged" };
        const protection = { ...space.protection, [command.option]: command.choice };
        if (command.choice === "inherit") delete protection[command.option];
        if (Object.keys(protection).length) space.protection = protection;
        else delete space.protection;
        // Nothing reloads: it applies as pages load.
        return done();
      }
      case "useAppProtection": {
        const space = library.spaces.find((each) => each.id === command.id);
        if (!space) throw new Error("that room no longer exists");
        if (!space.held?.length) return { kind: "unchanged" };
        const protection = { ...space.protection };
        for (const option of space.held) delete protection[option];
        if (Object.keys(protection).length) space.protection = protection;
        else delete space.protection;
        delete space.held;
        return done();
      }
      case "createLoginSet": {
        if (!library.takesLogins) throw new Error("your Mac does not offer sign-ins per room yet");
        if (!command.name.trim()) throw new Error("a room needs a name");
        const id = `logins-${nextItem++}`;
        (library.logins ??= []).push({ id, name: command.name.trim(), spaceIds: [] });
        emit();
        return { kind: "created", id };
      }
      case "renameLoginSet": {
        if (!command.name.trim()) throw new Error("a room needs a name");
        findSet(command.id).name = command.name.trim();
        return done();
      }
      case "deleteLoginSet": {
        findSet(command.id);
        if (library.spaces.some((space) => space.login === command.id))
          throw new Error("rooms still use these sign-ins; give them other sign-ins first");
        library.logins = (library.logins ?? []).filter((each) => each.id !== command.id);
        return done();
      }
      case "openRemoteTab":
        openTab(command.url, command.title, library.currentSpaceId);
        return done();
      case "setCarefulDeletes":
        library.carefulDeletes = command.careful;
        return done();
      case "restoreTrash": {
        const entry = removed.get(command.entry);
        const at = library.trash.findIndex((each) => each.id === command.entry);
        if (at < 0) throw new Error("that page is no longer kept");
        const [kept] = library.trash.splice(at, 1);
        if (entry?.kind === "space") library.spaces.splice(entry.at, 0, entry.space);
        if (entry?.kind === "item")
          library.spaces.find((each) => each.id === entry.spaceId)?.[entry.shelf].push(entry.item);
        if (!entry && kept?.url)
          library.spaces[0]?.pinned.push(item(`item-${nextItem++}`, kept.url, kept.name));
        return done();
      }
    }
  };

  const handlers: { [C in Command]: (args: Args<C>) => Reply<C> } = {
    mobile_bootstrap: () => {
      settleSplit();
      return copyOf(state);
    },
    tab_open: ({ url, private: isPrivate }) => {
      leaving(null);
      const address = url?.trim() ? resolve(url.trim()) : "";
      const opened = tab(address, address ? hostOf(address) : "", { private: isPrivate });
      state.tabs.push(opened);
      state.activeId = opened.id;
      if (address) {
        opened.loading = true;
        opened.progress = 0.3;
        settle(opened);
      }
      emit();
      return opened.id;
    },
    tab_close: ({ id }) => {
      const at = state.tabs.findIndex((item) => item.id === id);
      if (at < 0) throw new Error("no such tab");
      const space = spaceOf(id);
      const mates = state.tabs.filter((tab) => spaceOf(tab.id) === space);
      const mate = mates.findIndex((tab) => tab.id === id);
      state.tabs.splice(at, 1);
      if (previews.delete(id)) sendPreview({ id });
      // A pane closing gives its room to the pane beside it, which comes to
      // the front if the closed one was there.
      const beside = takePane(id);
      if (state.activeId === id)
        state.activeId = beside ?? (mates[mate + 1] ?? mates[mate - 1])?.id ?? null;
      emit();
    },
    tab_open_beside: ({ id }) => {
      if (!(state.device ?? "").startsWith("iPad"))
        throw new Error("only an iPad shows two pages side by side");
      openInSplit(find(id).id);
      emit();
    },
    tab_open_below: ({ id }) => {
      if (!(state.device ?? "").startsWith("iPad"))
        throw new Error("only an iPad shows two pages side by side");
      openInSplit(find(id).id);
      emit();
    },
    split_close: () => {
      if (!state.split) throw new Error("no pages are side by side");
      state.split = null;
      emit();
    },
    split_close_pane: ({ id }) => {
      const heir = takePane(find(id).id);
      if (heir === null) throw new Error("that tab is no pane");
      if (state.activeId === id) state.activeId = heir;
      emit();
    },
    tab_activate: ({ id }) => {
      leaving(find(id).id);
      state.activeId = find(id).id;
      emit();
    },
    tab_navigate: ({ id, input }) => {
      const target = find(id);
      if (!target.notPrivate) shownBefore.set(id, target.url);
      target.url = resolve(input);
      target.title = hostOf(target.url);
      target.notPrivate = null;
      // As native, with no https try: a page without https where the tab's
      // room warns shows the notice in place of the page.
      if (warnsWithoutHttps(id, target.url)) {
        target.notPrivate = target.url;
        target.loading = false;
        target.progress = 1;
        emit();
        return;
      }
      target.loading = true;
      target.progress = 0.3;
      target.canGoBack = true;
      target.canGoForward = false;
      emit();
      settle(target);
    },
    tab_back: ({ id }) => {
      const target = find(id);
      target.canGoBack = false;
      target.canGoForward = true;
      emit();
    },
    tab_forward: ({ id }) => {
      const target = find(id);
      target.canGoForward = false;
      target.canGoBack = true;
      emit();
    },
    tab_reload: ({ id }) => {
      const target = find(id);
      target.loading = true;
      target.progress = 0.2;
      emit();
      settle(target);
    },
    tab_stop: ({ id }) => {
      const target = find(id);
      target.loading = false;
      target.progress = 1;
      emit();
    },
    tab_share: ({ id }) => void find(id),
    tab_leave_not_private: ({ id }) => {
      const target = find(id);
      target.notPrivate = null;
      target.url = shownBefore.get(id) ?? "about:blank";
      emit();
    },
    tab_open_not_private: ({ id }) => {
      const target = find(id);
      const url = target.notPrivate;
      if (!url) throw new Error("no page to open");
      openedAnyway.add(`${spaceOf(id)} ${hostOf(url)}`);
      target.notPrivate = null;
      target.url = url;
      target.loading = true;
      emit();
      settle(target);
    },
    // Stands in for native's rule with one code, enough to show both menus.
    link_clean: ({ url }) => {
      const clean = state.settings.copyCleanLinks ? url.replace(/[?&]utm_source=[^&#]*/u, "") : url;
      const fixed = clean.includes("?") || !clean.includes("&") ? clean : clean.replace("&", "?");
      return { clean: fixed, changed: fixed !== url };
    },
    tab_find: ({ id }) => void find(id),
    chrome_set_layout: ({ layout }) => {
      if (layout.overlay && !covered) capture(state.activeId);
      covered = layout.overlay;
      options.onLayout?.(layout);
    },
    page_icons: () => (options.empty ? [] : SEED_ICONS.map((icon) => ({ ...icon }))),
    tab_previews: () => [...previews].map(([id, image]) => ({ id, image })),
    chrome_navigation: ({ shown }) => {
      state.navigation = shown;
      emit();
    },
    history_search: ({ query, limit }) => {
      const needle = query.toLowerCase();
      return history
        .filter(
          (entry) =>
            entry.title.toLowerCase().includes(needle) || entry.url.toLowerCase().includes(needle),
        )
        .slice(0, limit);
    },
    history_page: ({ before, limit }) =>
      history.filter((entry) => before === null || entry.id < before).slice(0, limit),
    history_forget: ({ urls }) => {
      const gone = new Set(urls);
      for (let at = history.length - 1; at >= 0; at -= 1)
        if (gone.has(history[at]!.url)) history.splice(at, 1);
    },
    history_clear: ({ start, end }) => {
      for (let at = history.length - 1; at >= 0; at -= 1) {
        const visited = history[at]!.visitedAt;
        if (visited >= start && visited < end) history.splice(at, 1);
      }
    },
    sync_pair: ({ link }) => {
      if (!isPairingLink(link)) throw new Error("bad link");
      state.sync = {
        ...state.sync,
        pairing: {
          stage: "waiting",
          macName: "MacBook Pro",
          code: "472 915",
          message: "Check that your Mac shows 472 915, then click Allow on the Mac.",
        },
      };
      emit();
    },
    sync_pairing_cancel: () => {
      state.sync = { ...state.sync, pairing: null };
      emit();
    },
    sync_scan: () => undefined,
    sync_unpair: () => {
      state.sync = { paired: false, enabled: false };
      // Sign-ins kept for spaces that wait on the Mac go with the pairing.
      library.waitingTabs = [];
      library.holdsSignIns = false;
      emit();
    },
    sync_choose_first: ({ code }) => {
      if (code !== "made-up-code") return "replaced";
      const { split, ...rest } = state.sync;
      if (!split) return state.sync.moved ? "looking" : "kept";
      state.sync = {
        ...rest,
        ...(split.other ? { moved: { name: split.other, out: false } } : {}),
      };
      emit();
      return "switched";
    },
    sync_now: () => {
      if (!state.sync.paired || !state.sync.enabled) throw new Error("not syncing");
      state.sync = { ...state.sync, lastSyncAt: now(), lastError: null };
      // As native: a sync runs the rooms' exchange with the Mac too, so the
      // rooms read as synced from then on.
      library.sync = {
        ...library.sync,
        macSupported: true,
        lastExchangeAt: now(),
        lastError: null,
      };
      emit();
      return copyOf(state.sync);
    },
    sync_devices_watch: () => undefined,
    // Native keeps the rules (ro_sync::identity); this stands in for them.
    device_rename: ({ name }) => {
      const kept = name.trim();
      // eslint-disable-next-line no-control-regex
      if (/[\u0000-\u001f\u007f-\u009f\u2028\u2029]/u.test(kept)) throw "hidden";
      if (!kept) throw "empty";
      if ([...kept].length > 40) throw "too_long";
      state.deviceName = kept;
      emit();
    },
    sync_set_enabled: ({ enabled }) => {
      if (!state.sync.paired) throw new Error("not paired");
      state.sync = { ...state.sync, enabled };
      emit();
    },
    settings_set: ({ settings }) => {
      if (settings.pageLayout !== state.settings.pageLayout) state.navigation = false;
      state.settings = { ...settings };
      emit();
      // As native: a room that uses the app settings follows them.
      emitLibrary();
    },
    blocker_retry: () => {
      if (state.blocker === "failed" || state.blocker === "late") {
        state.blocker = "ready";
        emit();
      }
    },
    library: ({ command }) => runLibrary(command),
    applets_list: () => applets.map((applet) => ({ ...applet })),
    applet_pair: ({ link }) => {
      const name = new URLSearchParams(link.slice(link.indexOf("?") + 1)).get("name");
      if (!name) throw new Error("not an applet pairing link");
      if (!applets.some((applet) => applet.name === name)) {
        // As native: a new copy names no icon until it is fetched.
        applets.push({ ...APPLET, name, ready: false, iconHash: null });
        emitApplets();
      }
    },
    applet_sync_now: ({ name }) => {
      const applet = applets.find((item) => item.name === name);
      if (!applet) throw new Error("not added");
      Object.assign(applet, { lastSyncAt: now() * 1000, pendingEntries: 0, pendingBlobs: 0 });
      return { ...applet };
    },
    applet_open: ({ name }) => {
      if (!applets.some((applet) => applet.name === name))
        throw new Error("this applet is not added");
      // As native: one tab per applet, reused, kept after every other tab.
      let opened = state.tabs.find((each) => each.url === `applet://${name}/`);
      if (!opened) {
        opened = tab(`applet://${name}/`, name);
        state.tabs.push(opened);
      }
      state.activeId = opened.id;
      emit();
      return opened.id;
    },
    applet_open_beside: ({ name }) => {
      if (!(state.device ?? "").startsWith("iPad"))
        throw new Error("only an iPad shows two pages side by side");
      if (!applets.some((applet) => applet.name === name))
        throw new Error("this applet is not added");
      const url = `applet://${name}/`;
      if (!state.activeId || find(state.activeId).url === url)
        throw new Error("no other page is in front to open it beside");
      let opened = state.tabs.find((each) => each.url === url);
      if (!opened) {
        opened = tab(url, name);
        state.tabs.push(opened);
      }
      openInSplit(opened.id);
      emit();
      return opened.id;
    },
    applet_open_below: ({ name }) => {
      if (!(state.device ?? "").startsWith("iPad"))
        throw new Error("only an iPad shows two pages side by side");
      if (!applets.some((applet) => applet.name === name))
        throw new Error("this applet is not added");
      const url = `applet://${name}/`;
      if (!state.activeId || find(state.activeId).url === url)
        throw new Error("no other page is in front to open it beside");
      let opened = state.tabs.find((each) => each.url === url);
      if (!opened) {
        opened = tab(url, name);
        state.tabs.push(opened);
      }
      openInSplit(opened.id);
      emit();
      return opened.id;
    },
    applet_icon: ({ name }) => {
      const applet = applets.find((item) => item.name === name);
      if (!applet) throw new Error("this applet is not added");
      return applet.iconHash ? APPLET_ICON : null;
    },
    applet_set_icon: ({ name, choice }) => {
      const applet = applets.find((item) => item.name === name);
      if (!applet) throw new Error("this applet is not added");
      const icon = choice?.icon ?? null;
      const color = choice?.color ?? 0;
      if (
        (icon && "symbol" in icon && (icon.symbol < 0 || icon.symbol > 19)) ||
        color < 0 ||
        color > 9
      )
        throw new Error("that icon is not one ro offers");
      // As native: a choice of nothing is no choice.
      applet.iconChoice = icon || color ? { ...(icon ? { icon } : {}), color } : null;
      emitApplets();
    },
    applet_remove: ({ name }) => {
      const at = applets.findIndex((applet) => applet.name === name);
      if (at >= 0) applets.splice(at, 1);
      connections.delete(name);
      emitApplets();
    },
    applet_connections_list: ({ name }) => connectionList(name),
    applet_connection_save: ({ applet, name, base, key, tokenCap, requestCap }) => {
      if (!applets.some((item) => item.name === applet))
        throw new Error("this applet is not added");
      if (!isConnectionName(name)) throw new Error("the name must be a short lower-case name");
      if (!isConnectionBase(base)) throw new Error("the address must start with https://");
      if (tokenCap !== undefined && (tokenCap < 0 || tokenCap > MAX_TOKEN_CAP))
        throw new Error("the token cap must be at most 1,000,000,000,000 a day");
      if (requestCap !== undefined && (requestCap < 0 || requestCap > MAX_REQUEST_CAP))
        throw new Error("the request cap must be at most 10,000,000 a day");
      const list = connections.get(applet) ?? [];
      const at = list.findIndex((item) => item.name === name);
      const host = (text: string) => new URL(text.trim()).host;
      const clean = base.trim().replace(/\/+$/u, "");
      if (at < 0) {
        if (!key) throw new Error("a new connection needs its key");
        if (list.length >= 8) throw new Error("an applet can have at most 8 connections");
        list.push({
          name,
          base: clean,
          keyed: true,
          tokenCap: tokenCap ?? DEFAULT_TOKEN_CAP,
          requestCap: requestCap ?? DEFAULT_REQUEST_CAP,
        });
      } else {
        const existing = list[at]!;
        if (!key && host(existing.base) !== host(clean))
          throw new Error("enter the key again when the server changes");
        list[at] = {
          name,
          base: clean,
          keyed: existing.keyed || !!key,
          tokenCap: tokenCap ?? existing.tokenCap,
          requestCap: requestCap ?? existing.requestCap,
        };
      }
      list.sort((a, b) => a.name.localeCompare(b.name));
      connections.set(applet, list);
      return connectionList(applet);
    },
    applet_connection_remove: ({ applet, name }) => {
      connections.set(
        applet,
        (connections.get(applet) ?? []).filter((item) => item.name !== name),
      );
      return connectionList(applet);
    },
    pencil_test_open: () => {
      const opened = tab("https://pencil-test.ro.invalid/", "Pencil test");
      state.tabs.push(opened);
      state.activeId = opened.id;
      emit();
      return opened.id;
    },
    report_device: () => ({ version: "0.1.0", system: "iOS 26.1", model: "iPhone17,1" }),
    keyboard_test_open: () => {
      const opened = tab("https://keyboard-test.ro.invalid/", "Keyboard and trackpad test");
      state.tabs.push(opened);
      state.activeId = opened.id;
      emit();
      return opened.id;
    },
  };

  return {
    calls,
    emit,
    library: () => {
      settleLibrary();
      return copyOf(library);
    },
    remote(change) {
      change(library);
      emitLibrary();
    },
    snapshot: () => copyOf(state),
    capture: (id) => capture(id),
    preview: (preview) => sendPreview(preview),
    failNext: (command) => void failing.add(command),
    async invoke(command, args) {
      calls.push({ command, args: copyOf(args) });
      await Promise.resolve();
      if (failing.delete(command)) throw new Error(`${command} failed`);
      return copyOf(handlers[command](args));
    },
    async onState(handler) {
      listeners.add(handler);
      return () => void listeners.delete(handler);
    },
    async onLibrary(handler) {
      libraryListeners.add(handler);
      return () => void libraryListeners.delete(handler);
    },
    notify(message) {
      for (const listener of noticeListeners) listener(message);
    },
    approve() {
      state.sync = { paired: true, enabled: true, lastSyncAt: null, macName: "MacBook Pro" };
      emit();
    },
    endPairing(message) {
      state.sync = {
        ...state.sync,
        pairing: { stage: "ended", macName: "MacBook Pro", message },
      };
      emit();
    },
    async onNotice(handler) {
      noticeListeners.add(handler);
      return () => void noticeListeners.delete(handler);
    },
    command(command) {
      for (const listener of commandListeners) listener(command);
    },
    async onCommand(handler) {
      commandListeners.add(handler);
      return () => void commandListeners.delete(handler);
    },
    async onApplets(handler) {
      appletListeners.add(handler);
      return () => void appletListeners.delete(handler);
    },
    async onIcons(handler) {
      iconListeners.add(handler);
      return () => void iconListeners.delete(handler);
    },
    async onPreview(handler) {
      previewListeners.add(handler);
      return () => void previewListeners.delete(handler);
    },
  };
}

/**
 * The browser preview's stand-in for native page views: a plain box placed
 * where the chrome reports the page area, hidden while a sheet covers it.
 * It shows what native would honour, so a wrong inset is visible at once.
 */
export function previewTransport(): Transport {
  const params = new URLSearchParams(location.search);
  const page = document.createElement("div");
  page.setAttribute("aria-hidden", "true");
  page.dataset.previewPage = "";
  Object.assign(page.style, {
    position: "fixed",
    zIndex: "50",
    display: "none",
    boxSizing: "border-box",
    padding: "24px 20px",
    overflow: "hidden",
    background: "var(--color-surface)",
    color: "var(--color-text)",
    font: "16px/1.5 -apple-system, system-ui, sans-serif",
  });
  document.body.append(page);
  // Native's floating button, which brings the bars back in the
  // whole-screen layout.
  const button = document.createElement("button");
  button.type = "button";
  button.textContent = "≡";
  Object.assign(button.style, {
    position: "fixed",
    zIndex: "51",
    top: "12px",
    right: "12px",
    width: "36px",
    height: "36px",
    borderRadius: "18px",
    display: "none",
  });
  document.body.append(button);
  let active: Tab | null = null;
  let layout: PageLayout | null = null;
  const paint = () => {
    const shown = !!layout && !layout.overlay && !!active?.url;
    page.style.display = shown ? "block" : "none";
    button.style.display = shown && layout?.whole && !layout.cover ? "block" : "none";
    if (!layout || !active) return;
    button.setAttribute("aria-label", layout.navigation ? "Hide navigation" : "Show navigation");
    Object.assign(page.style, {
      top: `${layout.top}px`,
      right: `${layout.right}px`,
      bottom: `${layout.bottom}px`,
      left: `${layout.left}px`,
      opacity: layout.cover ? "0.5" : "1",
    });
    const lines = Array.from(
      { length: 14 },
      (_, at) =>
        `<div style="height:12px;margin:14px 0;border-radius:6px;background:var(--color-fill-strong);width:${92 - ((at * 37) % 45)}%"></div>`,
    ).join("");
    page.innerHTML = `<div style="font-weight:700;font-size:26px;line-height:1.2;margin-bottom:6px"></div><div style="opacity:.6;font-size:14px"></div>${lines}`;
    page.children[0]!.textContent = active.title;
    page.children[1]!.textContent = active.url;
  };
  const transport = createMockTransport({
    paired: params.has("paired"),
    empty: params.has("empty"),
    loadMs: 700,
    onLayout: (next) => {
      layout = next;
      paint();
    },
  });
  void transport.onState((state) => {
    active = state.tabs.find((item) => item.id === state.activeId) ?? null;
    paint();
  });
  button.addEventListener("click", () => {
    void transport.invoke("chrome_navigation", { shown: !layout?.navigation });
  });
  const snapshot = transport.snapshot();
  active = snapshot.tabs.find((item) => item.id === snapshot.activeId) ?? null;
  return transport;
}
