import type { ReportKind } from "$features/report/mobile";
import { copy } from "./copy";
import * as pageIcons from "./icons.svelte";
import type {
  DeviceNameRefusal,
  FirstChoice,
  AppletIconChoice,
  AppletInfo,
  Args,
  ChromeCommand,
  Command,
  DeleteWarning,
  LibraryCommand,
  LibraryReply,
  LibraryState,
  LinkClean,
  PageLayoutMode,
  Reply,
  SearchEngine,
  Settings,
  PageIcon,
  ReportDevice,
  RoomProtection,
  Shelf,
  SpaceLook,
  State,
  TabPreview,
  Transport,
} from "./ipc";
import { isBlank } from "./model/format";
import { appletNameOf, isAppletIconUrl } from "./model/applets";
import {
  asksToConfirm,
  browsingTabs,
  loginSetsOf,
  openTabsInSpace,
  sameLook,
  tabsInSpace,
  type Ask,
} from "./model/spaces";
import {
  LayoutReporter,
  shortcutOf,
  showsNavigation,
  type Insets,
  type SheetArea,
  type Viewport,
} from "./model/layout";
import { isPairingLink } from "./model/pairing";
import { changedChoices } from "./model/protection";
import { keptPreviews, withPreview } from "./model/previews";
import {
  HIDDEN,
  nextOffer,
  offerShown,
  systemClock,
  wakeAt,
  type Clock,
  type Offer,
  type OfferEvent,
} from "./model/screenshot-offer";

/**
 * A full-screen sheet on the phone, a panel on the iPad. "space" edits or
 * makes a space, "appletIcon" picks an applet's icon, "move" moves a tab or
 * a kept page to another space,
 * "confirm" asks before a delete, and "ask" before pages reload with other
 * sign-ins or a set of sign-ins goes; each opens over the sheet it came from
 * and goes back to it. "devices" lists what is open on the other devices.
 */
export type Sheet =
  | "search"
  | "tabs"
  | "devices"
  | "history"
  | "settings"
  | "menu"
  | "space"
  | "appletIcon"
  | "move"
  | "confirm"
  | "ask"
  | "report";

/** What Move to space moves: one of this device's tabs, or a kept page. */
export type Moving = { kind: "tab"; id: string } | { kind: "item"; id: string; shelf: Shelf };

/** Where a submitted address goes: the current tab, or a tab opened for it. */
export type SearchTarget = { kind: "active" } | { kind: "new"; private: boolean };

const NOTICE_MS = 4000;

const initial = (): State => ({
  tabs: [],
  activeId: null,
  sync: { paired: false, enabled: false },
  settings: {
    searchEngine: "duckduckgo",
    contentBlocking: true,
    pageLayout: "whole",
    globalPrivacyControl: true,
    removeTrackingCodes: false,
    copyCleanLinks: true,
  },
  navigation: false,
});

const emptyLibrary = (): LibraryState => ({
  spaces: [],
  currentSpaceId: null,
  tabSpaces: {},
  tabItems: {},
  devices: [],
  carefulDeletes: false,
  trash: [],
  sync: { pendingEdits: 0 },
});

/** Native's refusal in plain words, as it sent them, or the general one. */
function refusalOf(error: unknown): string {
  const text = typeof error === "string" ? error : error instanceof Error ? error.message : "";
  return text
    ? text.charAt(0).toUpperCase() + text.slice(1) + (/[.!?]$/u.test(text) ? "" : ".")
    : copy.failed;
}

/**
 * The mobile chrome's one store. It projects native's state, which arrives
 * whole after every change, and turns taps into commands. Nothing here
 * claims a command worked: the screen changes when native's state says so,
 * and a refused command leaves a notice.
 */
export class MobileController {
  state = $state<State>(initial());
  ready = $state(false);
  sheet = $state<Sheet | null>(null);
  target = $state<SearchTarget>({ kind: "active" });
  notice = $state<string | null>(null);
  syncing = $state(false);
  /** The shared spaces and the other devices, as native last sent them. */
  library = $state<LibraryState>(emptyLibrary());
  /** The delete the confirm sheet asks about. */
  warning = $state<DeleteWarning | null>(null);
  /** The space the space sheet edits; null while it makes a new one. */
  editing = $state<string | null>(null);
  moving = $state<Moving | null>(null);
  /** What the ask sheet asks before native goes on. */
  ask = $state<Ask | null>(null);
  /** The phone's tab grid shows this device's tabs, or the other devices'. */
  gridView = $state<"here" | "devices">("here");
  /** Devices whose tabs are folded away, by id. */
  folded = $state<Record<string, boolean>>({});
  /** The iPad layout (the view measures it); a phone has no sidebar. */
  wide = $state(false);
  /** The iPad sidebar is open while the bars show. */
  sidebar = $state(true);
  /** The paired applets, which the switcher lists after the spaces. */
  applets = $state<AppletInfo[]>([]);
  /** The applet whose icon the icon sheet picks. */
  editingApplet = $state<string | null>(null);
  /** What the report sheet writes: a fault or a feature. Its words live in
   *  the sheet and go with it. */
  reporting = $state<ReportKind | null>(null);
  /** The report sheet came from the screenshot bar: it asks for the picture first. */
  reportPictureFirst = $state(false);
  /** The bar a screenshot brings; see {@link nextOffer}. */
  offer = $state<Offer>(HIDDEN);
  /**
   * Each tab's page as it last looked, by tab id: a small JPEG native made as
   * the page left the screen. Never a private tab's.
   */
  previews = $state<Record<string, string>>({});
  /** Each applet's own icon as native last gave it, by name, with the hash it is of. */
  appletIcons = $state<Record<string, { hash: string; url: string | null }>>({});

  activeTab = $derived(this.state.tabs.find((tab) => tab.id === this.state.activeId) ?? null);
  currentSpace = $derived(
    this.library.spaces.find((space) => space.id === this.library.currentSpaceId) ?? null,
  );
  /** Every tab of this device in the space shown, those opened from a kept page too. */
  spaceTabs = $derived(tabsInSpace(this.state.tabs, this.library, this.library.currentSpaceId));
  /** The space shown's open tabs, drawn as tabs: not those its kept pages show. */
  openTabs = $derived(openTabsInSpace(this.state.tabs, this.library, this.library.currentSpaceId));
  /** This device's tabs but the applets': what "all tabs" counts. */
  browsingTabs = $derived(browsingTabs(this.state.tabs));
  paired = $derived(this.state.sync.paired);
  /** Edits made here wait for the Mac. */
  waitingToSync = $derived(this.state.sync.paired && this.library.sync.pendingEdits > 0);
  overlay = $derived(this.sheet !== null);
  /** No page to show: no tab, or a new tab with nothing loaded. */
  blank = $derived(!this.activeTab || isBlank(this.activeTab.url));
  /** Why the current page did not load, shown in its place. */
  failure = $derived(this.blank ? null : (this.activeTab?.error ?? null));
  /** A page without https the current tab's room warns about: its address,
   *  shown as ro's notice in place of the page. */
  notPrivate = $derived(this.activeTab?.notPrivate ?? null);
  /**
   * The page in front waits for the blocker's rule list: native holds its
   * load, and its view, until the list is attached.
   */
  blockerWait = $derived(
    this.state.blocker === "preparing" &&
      this.state.settings.contentBlocking &&
      !this.blank &&
      this.failure === null &&
      this.notPrivate === null,
  );
  whole = $derived(this.state.settings.pageLayout === "whole");
  /** The panes show now: each draws in its own part of the page area. */
  panesShown = $derived(this.state.split?.shown ?? false);
  /**
   * The applet in front, which takes the whole screen: native places it over
   * the window whatever the page layout says, and its floating button is
   * the Back button. Null while a web page or the start page is in front,
   * or the applet did not load (its failure shows with the bars).
   */
  frontApplet = $derived(
    this.ready && this.activeTab && !this.failure && !this.notPrivate && !this.panesShown
      ? appletNameOf(this.activeTab.url)
      : null,
  );
  /** Up to four tabs sharing the page area, shown or not; native keeps them. */
  split = $derived(this.state.split ?? null);
  /** Where one more pane fits beside the tab in front; native decides by the panes' least sizes. */
  splitRoom = $derived(this.state.splitRoom ?? { beside: false, below: false });
  /**
   * An iPad puts two tabs side by side; an iPhone never does. Native
   * decides as well, and refuses a split on an iPhone.
   */
  canSplit = $derived((this.state.device ?? "").startsWith("iPad"));
  /** Whether the bars show; see {@link showsNavigation}. Never over an applet. */
  navigationShown = $derived(
    this.frontApplet === null &&
      showsNavigation(this.state.settings.pageLayout, this.state.navigation, {
        blank: !this.ready || this.blank,
        failed: this.failure !== null || this.notPrivate !== null || this.blockerWait,
        sheet: this.sheet !== null,
        notice: this.notice !== null || offerShown(this.offer),
      }),
  );

  readonly #transport: Transport;
  readonly #layout: LayoutReporter;
  #heard = false;
  #heardLibrary = false;
  /** The sheets a nested sheet goes back to, innermost last. */
  #under: Sheet[] = [];
  #unlisten: Array<() => void> = [];
  #noticeTimer: ReturnType<typeof setTimeout> | undefined;
  #disposed = false;
  /** The views showing the other devices' tabs now. */
  #watching = 0;

  readonly #clock: Clock;
  #offerTimer: unknown;

  constructor(transport: Transport, clock: Clock = systemClock) {
    this.#transport = transport;
    this.#clock = clock;
    this.#layout = new LayoutReporter(
      (layout) => this.#transport.invoke("chrome_set_layout", { layout }),
      () => undefined,
    );
  }

  /** Listens before it reads, so a change made during startup is never lost. */
  async start(): Promise<void> {
    const unlisten = await Promise.all([
      this.#transport.onState((state) => {
        this.#heard = true;
        this.#project(state);
        this.ready = true;
      }),
      this.#transport.onLibrary((library) => {
        this.#heardLibrary = true;
        this.library = library;
      }),
      this.#transport.onNotice((message) => this.#say(message)),
      this.#transport.onCommand((command) => this.#command(command)),
      this.#transport.onApplets((applets) => this.#setApplets(applets)),
      this.#transport.onIcons((icons) => this.#takeIcons(icons)),
      this.#transport.onPreview((preview) => this.#takePreview(preview)),
    ]);
    if (this.#disposed) {
      for (const stop of unlisten) stop();
      return;
    }
    this.#unlisten = unlisten;
    try {
      const state = await this.#transport.invoke("mobile_bootstrap", {});
      // An event is newer than the startup read; it wins.
      if (!this.#heard && !this.#disposed) this.#project(state);
    } catch {
      this.#say(copy.failed);
    }
    try {
      const reply = await this.#transport.invoke("library", { command: { kind: "state" } });
      if (reply.kind === "state" && !this.#heardLibrary && !this.#disposed)
        this.library = reply.state;
    } catch {
      // Spaces open with the app; the event brings them.
    }
    await this.refreshApplets();
    await this.#readPictures();
    if (!this.#disposed) this.ready = true;
  }

  /** The site icons and tab previews native holds at launch; events bring the rest. */
  async #readPictures(): Promise<void> {
    try {
      const icons = await this.#transport.invoke("page_icons", {});
      if (!this.#disposed) this.#takeIcons(icons);
    } catch {
      // A site's letter shows until its page gives its icon.
    }
    try {
      const previews = await this.#transport.invoke("tab_previews", {});
      for (const preview of previews) if (!this.#disposed) this.#takePreview(preview);
    } catch {
      // A card shows its mark until its page is next captured.
    }
  }

  #takeIcons(icons: PageIcon[]): void {
    pageIcons.take(icons);
  }

  #takePreview(preview: TabPreview): void {
    this.previews = withPreview(this.previews, preview, this.state.tabs);
  }

  /** Tab `id`'s page as it last looked, a JPEG `data:` URL, when it has one. */
  previewOf(id: string): string | null {
    return this.previews[id] ?? null;
  }

  /** Reads the paired applets again; on a failure the list stays as it was. */
  async refreshApplets(): Promise<void> {
    try {
      const applets = await this.#transport.invoke("applets_list", {});
      if (!this.#disposed) this.#setApplets(applets);
    } catch {
      // The applets event brings the list after the next pairing.
    }
  }

  #setApplets(applets: AppletInfo[]): void {
    this.applets = applets;
    void this.#loadIcons(applets);
  }

  /**
   * Asks native for each applet's own icon whose file changed since it was
   * last read, and forgets those of applets gone. Native gives the bytes as
   * a data: URL; the chrome never loads `applet://`.
   */
  async #loadIcons(applets: AppletInfo[]): Promise<void> {
    const kept: Record<string, { hash: string; url: string | null }> = {};
    const wanted: Array<{ name: string; hash: string }> = [];
    for (const applet of applets) {
      const hash = applet.iconHash ?? null;
      if (!hash) continue;
      const known = this.appletIcons[applet.name];
      if (known?.hash === hash) kept[applet.name] = known;
      else wanted.push({ name: applet.name, hash });
    }
    this.appletIcons = kept;
    for (const { name, hash } of wanted) {
      let url: string | null;
      try {
        const answer = await this.#transport.invoke("applet_icon", { name });
        url = isAppletIconUrl(answer) ? answer : null;
      } catch {
        // No icon this time: its letter shows, and the next list asks again.
        continue;
      }
      const now = this.applets.find((applet) => applet.name === name);
      if (this.#disposed || now?.iconHash !== hash) continue;
      this.appletIcons = { ...this.appletIcons, [name]: { hash, url } };
    }
  }

  /** Applet `name`'s own icon, a data: URL, when it has one here. */
  appletIcon(name: string): string | null {
    return this.appletIcons[name]?.url ?? null;
  }

  /** Opens the icon sheet for applet `name`. */
  editAppletIcon(name: string): void {
    this.editingApplet = name;
    this.#over("appletIcon");
  }

  /**
   * Keeps the icon picked for the applet the icon sheet shows, or with null
   * goes back to its own; the sheet closes once native has kept it.
   */
  async saveAppletIcon(choice: AppletIconChoice | null): Promise<boolean> {
    const name = this.editingApplet;
    if (name === null) return false;
    try {
      await this.#call("applet_set_icon", { name, choice });
    } catch (error) {
      this.#say(refusalOf(error));
      return false;
    }
    if (this.sheet === "appletIcon") this.close();
    await this.refreshApplets();
    return true;
  }

  /**
   * Brings applet `name` over the whole screen, as it was left: native
   * reuses its one tab and remembers what was in front, which its Back
   * button goes back to.
   */
  async openApplet(name: string): Promise<void> {
    this.#closeAll();
    if (this.frontApplet === name) return;
    await this.#attempt(() => this.#call("applet_open", { name }));
  }

  /**
   * Whether tab `id` can go in a new pane `place`d after the tab in front:
   * an iPad with room for one more pane, and `id` not the tab in front nor
   * already a pane beside it.
   */
  #canOpenIn(id: string, room: boolean): boolean {
    const front = this.activeTab;
    if (!this.canSplit || !room || !front || front.id === id) return false;
    return !(this.inSplit(id) && this.inSplit(front.id));
  }

  /** Whether "Open beside" can put tab `id` in a new pane beside the tab in front. */
  canOpenBeside(id: string): boolean {
    return this.#canOpenIn(id, this.splitRoom.beside);
  }

  /** Whether "Open below" can put tab `id` in a new pane below the tab in front. */
  canOpenBelow(id: string): boolean {
    return this.#canOpenIn(id, this.splitRoom.below);
  }

  #canOpenAppletIn(name: string, room: boolean): boolean {
    const front = this.activeTab;
    if (!front || appletNameOf(front.url) === name) return false;
    const tab = this.state.tabs.find((each) => appletNameOf(each.url) === name);
    return tab ? this.#canOpenIn(tab.id, room) : this.canSplit && room;
  }

  /** Whether "Open beside" can put applet `name` in a new pane beside the tab in front. */
  canOpenAppletBeside(name: string): boolean {
    return this.#canOpenAppletIn(name, this.splitRoom.beside);
  }

  /** Whether "Open below" can put applet `name` in a new pane below the tab in front. */
  canOpenAppletBelow(name: string): boolean {
    return this.#canOpenAppletIn(name, this.splitRoom.below);
  }

  /** Whether tab `id` is one of the panes. */
  inSplit(id: string): boolean {
    return this.split?.panes.includes(id) ?? false;
  }

  /**
   * Opens tab `id` in a new pane beside the tab in front, as "Open beside"
   * does: they share its part of the page area side by side, and `id` takes
   * the focus.
   */
  async openBeside(id: string): Promise<void> {
    this.#closeAll();
    await this.#refusable(() => this.#call("tab_open_beside", { id }));
  }

  /** Opens tab `id` in a new pane below the tab in front, stacked; it takes the focus. */
  async openBelow(id: string): Promise<void> {
    this.#closeAll();
    await this.#refusable(() => this.#call("tab_open_below", { id }));
  }

  /** Opens applet `name` beside the tab in front, as a pane, not the whole screen. */
  async openAppletBeside(name: string): Promise<void> {
    this.#closeAll();
    await this.#refusable(() => this.#call("applet_open_beside", { name }));
  }

  /** Opens applet `name` below the tab in front, as a pane. */
  async openAppletBelow(name: string): Promise<void> {
    this.#closeAll();
    await this.#refusable(() => this.#call("applet_open_below", { name }));
  }

  /** Closes tab `id`'s pane; the tab stays open, and the pane beside it takes its room. */
  async closePane(id: string): Promise<void> {
    await this.#refusable(() => this.#call("split_close_pane", { id }));
  }

  /** Ends the split: the focused pane fills the page area alone. */
  async closeSplit(): Promise<void> {
    await this.#refusable(() => this.#call("split_close", {}));
  }

  dispose(): void {
    this.#disposed = true;
    for (const stop of this.#unlisten) stop();
    this.#unlisten = [];
    clearTimeout(this.#noticeTimer);
    this.#clock.clearTimeout(this.#offerTimer);
    pageIcons.clear();
  }

  /**
   * The page rect the chrome leaves free, the viewport it is in, and what an
   * open sheet does to it, measured by the view.
   */
  reportLayout(insets: Insets, viewport: Viewport, sheet: SheetArea): void {
    this.#layout.report({
      ...insets,
      ...sheet,
      width: viewport.width,
      height: viewport.height,
      whole: this.whole,
      navigation: this.navigationShown,
    });
  }

  /** Shows or puts away the navigation in the whole-screen layout. */
  async setNavigation(shown: boolean): Promise<void> {
    await this.#attempt(() => this.#call("chrome_navigation", { shown }));
  }

  /** Option-Command-T: the bars, or over an applet (which never shows them) the switcher. */
  async toggleNavigation(): Promise<void> {
    if (this.frontApplet !== null) this.open("tabs");
    else if (this.whole) await this.setNavigation(!this.navigationShown);
  }

  /** Shows the navigation with the address field open, as Command-L does. */
  showAddress(): void {
    if (this.activeTab) this.open("search");
    else this.startNewTab();
  }

  /**
   * Shows or hides the iPad sidebar, as Shift-Command-L does. In the
   * whole-screen layout the bars come with it. A phone shows its tabs.
   */
  async toggleSidebar(): Promise<void> {
    if (!this.wide) {
      this.open("tabs");
      return;
    }
    if (!this.navigationShown) {
      this.sidebar = true;
      await this.setNavigation(true);
      return;
    }
    this.sidebar = !this.sidebar;
  }

  /** Acts on a shortcut pressed while the chrome has focus; true when it was one. */
  shortcut(key: Parameters<typeof shortcutOf>[0]): boolean {
    const found = shortcutOf(key);
    if (found === "toggle") void this.toggleNavigation();
    if (found === "address") this.showAddress();
    return found !== null;
  }

  open(sheet: Sheet): void {
    if (sheet === "search") this.target = { kind: "active" };
    this.#under = [];
    this.sheet = sheet;
  }

  /** Opens a sheet over the one open now, which it goes back to. */
  #over(sheet: Sheet): void {
    if (this.sheet && this.sheet !== sheet) this.#under.push(this.sheet);
    this.sheet = sheet;
  }

  /** Opens the address sheet to start a new tab, which exists only once submitted. */
  startNewTab(isPrivate = false): void {
    this.target = { kind: "new", private: isPrivate };
    this.sheet = "search";
  }

  /** Closes the sheet on top: a nested one goes back to the one under it. */
  close(): void {
    if (this.sheet === "confirm") this.warning = null;
    if (this.sheet === "move") this.moving = null;
    if (this.sheet === "ask") this.ask = null;
    if (this.sheet === "report") this.reporting = null;
    this.sheet = this.#under.pop() ?? null;
  }

  /** Closes every sheet, as opening a page does. */
  #closeAll(): void {
    this.#under = [];
    this.warning = null;
    this.moving = null;
    this.ask = null;
    this.reporting = null;
    this.sheet = null;
  }

  /** Shows a short message, as when a command a view sent was refused. */
  say(message: string): void {
    this.#say(message);
  }

  dismissNotice(): void {
    clearTimeout(this.#noticeTimer);
    this.notice = null;
  }

  /** Goes to what was typed: an address or search words, which native resolves. */
  async submit(input: string): Promise<void> {
    const text = input.trim();
    if (!text) return;
    const target = this.target;
    const active = this.activeTab;
    this.#closeAll();
    await this.#attempt(async () => {
      if (target.kind === "active" && active) {
        await this.#call("tab_navigate", { id: active.id, input: text });
        return;
      }
      // tab_open resolves an address or search words as tab_navigate does.
      await this.#call("tab_open", {
        url: text,
        private: target.kind === "new" && target.private,
      });
    });
  }

  /** Opens a known address, in the current tab or a new one. */
  async visit(url: string, inNewTab = false): Promise<void> {
    const active = this.activeTab;
    this.#closeAll();
    await this.#attempt(async () => {
      if (!inNewTab && active && !active.private) {
        await this.#call("tab_navigate", { id: active.id, input: url });
        return;
      }
      await this.#call("tab_open", { url, private: false });
    });
  }

  async activate(id: string): Promise<void> {
    this.#closeAll();
    if (id === this.state.activeId) return;
    await this.#attempt(() => this.#call("tab_activate", { id }));
  }

  async closeTab(id: string): Promise<void> {
    await this.#attempt(() => this.#call("tab_close", { id }));
  }

  async back(): Promise<void> {
    const tab = this.activeTab;
    if (tab?.canGoBack) await this.#attempt(() => this.#call("tab_back", { id: tab.id }));
  }

  async forward(): Promise<void> {
    const tab = this.activeTab;
    if (tab?.canGoForward) await this.#attempt(() => this.#call("tab_forward", { id: tab.id }));
  }

  async reloadOrStop(): Promise<void> {
    const tab = this.activeTab;
    if (!tab) return;
    await this.#attempt(() => this.#call(tab.loading ? "tab_stop" : "tab_reload", { id: tab.id }));
  }

  /** "Go back" on the notice before a page without https. */
  async leaveNotPrivate(id: string): Promise<void> {
    await this.#attempt(() => this.#call("tab_leave_not_private", { id }));
  }

  /** "Open anyway" on that notice: its host opens in this room until ro closes. */
  async openNotPrivate(id: string): Promise<void> {
    await this.#attempt(() => this.#call("tab_open_not_private", { id }));
  }

  /** Opens the system share sheet for the current page. */
  async share(): Promise<void> {
    const tab = this.activeTab;
    this.#closeAll();
    if (tab) await this.#attempt(() => this.#call("tab_share", { id: tab.id }));
  }

  /** The address to copy for `url`, as native's rule and the person's setting
   *  say; the address as it is when native cannot answer. */
  async cleanLink(url: string): Promise<LinkClean> {
    try {
      return await this.#call("link_clean", { url });
    } catch {
      return { clean: url, changed: false };
    }
  }

  /** Shows the find bar over the current page. */
  async findInPage(): Promise<void> {
    const tab = this.activeTab;
    this.#closeAll();
    if (tab) await this.#attempt(() => this.#call("tab_find", { id: tab.id }));
  }

  /** Opens a copy of a tab's page in a new tab next to it, private if it is. */
  async duplicate(id: string): Promise<void> {
    const tab = this.state.tabs.find((item) => item.id === id);
    if (!tab || isBlank(tab.url)) return;
    this.#closeAll();
    await this.#attempt(() => this.#call("tab_open", { url: tab.url, private: tab.private }));
  }

  /** Opens the built-in keyboard and trackpad test page in a new tab. */
  async openKeyboardTest(): Promise<void> {
    this.#closeAll();
    await this.#attempt(() => this.#call("keyboard_test_open", {}));
  }

  /** Opens the report sheet over Settings, which Cancel goes back to. */
  openReport(kind: ReportKind): void {
    this.reporting = kind;
    this.reportPictureFirst = false;
    this.#over("report");
  }

  /** The screenshot bar's button: a fault report that asks for the picture first. */
  reportScreenshot(): void {
    this.#offerEvent({ type: "close" });
    this.reporting = "fault";
    this.reportPictureFirst = true;
    this.open("report");
  }

  /** The screenshot bar's close control. */
  closeOffer(): void {
    this.#offerEvent({ type: "close" });
  }

  /** Focus or a finger is on the bar (true), or left it (false): its time
   *  stands still while the person is on it. */
  holdOffer(held: boolean): void {
    this.#offerEvent({ type: held ? "hold" : "release", at: this.#clock.now() });
  }

  async setReportAfterScreenshot(reportAfterScreenshot: boolean): Promise<void> {
    if (!reportAfterScreenshot) this.#offerEvent({ type: "close" });
    await this.#saveSettings({ ...this.state.settings, reportAfterScreenshot });
  }

  /** Moves the bar on, and wakes again when its time runs out. */
  #offerEvent(event: OfferEvent): void {
    if (this.#disposed) return;
    this.offer = nextOffer(this.offer, event);
    this.#clock.clearTimeout(this.#offerTimer);
    const wake = wakeAt(this.offer);
    if (wake === null) return;
    this.#offerTimer = this.#clock.setTimeout(
      () => this.#offerEvent({ type: "tick", at: this.#clock.now() }),
      Math.max(0, wake - this.#clock.now()),
    );
  }

  /**
   * What "Add device info" would add: read on this device, sent nowhere;
   * null when the system gives nothing.
   */
  async reportDevice(): Promise<ReportDevice | null> {
    try {
      return await this.#call("report_device", {});
    } catch {
      return null;
    }
  }

  /**
   * Opens GitHub's new-issue page at the address the person has read, as a
   * page of its own: the one moment anything of the report leaves.
   */
  async sendReport(url: string, stay = false): Promise<void> {
    // The sheet stays over the page when it has something to say about
    // pasting there; Done then closes it.
    if (!stay) this.#closeAll();
    await this.#attempt(() => this.#call("tab_open", { url, private: false }));
  }

  /** Opens the built-in Apple Pencil test page in a new tab. */
  async openPencilTest(): Promise<void> {
    this.#closeAll();
    await this.#attempt(() => this.#call("pencil_test_open", {}));
  }

  async setSearchEngine(searchEngine: SearchEngine): Promise<void> {
    await this.#saveSettings({ ...this.state.settings, searchEngine });
  }

  async setContentBlocking(contentBlocking: boolean): Promise<void> {
    await this.#saveSettings({ ...this.state.settings, contentBlocking });
  }

  /** Makes the blocker's rule list again after it failed or while it is late. */
  async retryBlocker(): Promise<void> {
    await this.#attempt(() => this.#call("blocker_retry", {}));
  }

  async setPageLayout(pageLayout: PageLayoutMode): Promise<void> {
    await this.#saveSettings({ ...this.state.settings, pageLayout });
  }

  async setGlobalPrivacyControl(globalPrivacyControl: boolean): Promise<void> {
    await this.#saveSettings({ ...this.state.settings, globalPrivacyControl });
  }

  async setRemoveTrackingCodes(removeTrackingCodes: boolean): Promise<void> {
    await this.#saveSettings({ ...this.state.settings, removeTrackingCodes });
  }

  /** The app setting for rounding the page size, in rooms that use it. */
  async setRoundPageSize(roundPageSize: boolean): Promise<void> {
    await this.#saveSettings({ ...this.state.settings, roundPageSize });
  }

  /** The app setting for strict rooms, in rooms that use it. */
  async setStrictRooms(strictRooms: boolean): Promise<void> {
    await this.#saveSettings({ ...this.state.settings, strictRooms });
  }

  /** The app setting for the cookie-banner list, in rooms that use it. */
  async setBlockCookieBanners(blockCookieBanners: boolean): Promise<void> {
    await this.#saveSettings({ ...this.state.settings, blockCookieBanners });
  }

  /** The app setting for the warning before a page without https, in rooms that use it. */
  async setHttpsWarning(httpsWarning: boolean): Promise<void> {
    await this.#saveSettings({ ...this.state.settings, httpsWarning });
  }

  async setFraudWarnings(fraudWarnings: boolean): Promise<void> {
    await this.#saveSettings({ ...this.state.settings, fraudWarnings });
  }

  async setCopyCleanLinks(copyCleanLinks: boolean): Promise<void> {
    await this.#saveSettings({ ...this.state.settings, copyCleanLinks });
  }

  /** False, with nothing sent, when the text is not a pairing link. */
  async pair(link: string): Promise<boolean> {
    if (!isPairingLink(link)) {
      this.#say(copy.pairInvalid);
      return false;
    }
    return this.#attempt(() => this.#call("sync_pair", { link: link.trim() }));
  }

  /** Opens the native camera scanner; a code it reads asks to pair as a scanned link does. */
  async scan(): Promise<void> {
    await this.#attempt(() => this.#call("sync_scan", {}));
  }

  /** Forgets a pairing that waits for the Mac's approval, or one that ended. */
  async cancelPairing(): Promise<void> {
    await this.#attempt(() => this.#call("sync_pairing_cancel", {}));
  }

  async unpair(): Promise<void> {
    await this.#attempt(() => this.#call("sync_unpair", {}));
  }

  /**
   * Says which of two first computers is the person's, by their recovery
   * code. The code goes to native and is kept nowhere.
   */
  async chooseFirst(code: string): Promise<FirstChoice | "failed"> {
    try {
      return await this.#call("sync_choose_first", { code });
    } catch {
      return "failed";
    }
  }

  /**
   * Names this device. Null once native kept the name, else the rule it
   * broke, or "failed" when it could not be kept.
   */
  async renameDevice(name: string): Promise<DeviceNameRefusal | "failed" | null> {
    try {
      await this.#call("device_rename", { name });
      return null;
    } catch (error) {
      const said = typeof error === "string" ? error : error instanceof Error ? error.message : "";
      return said === "empty" || said === "too_long" || said === "hidden" ? said : "failed";
    }
  }

  async setSyncEnabled(enabled: boolean): Promise<void> {
    await this.#attempt(() => this.#call("sync_set_enabled", { enabled }));
  }

  async syncNow(): Promise<void> {
    if (this.syncing) return;
    this.syncing = true;
    try {
      const sync = await this.#call("sync_now", {});
      if (!this.#disposed) this.state = { ...this.state, sync };
    } catch {
      this.#say(copy.macUnreachable);
    } finally {
      this.syncing = false;
    }
  }

  /* Spaces. Native decides; the screen changes when its library event says so. */

  /** Runs a library command; a refusal shows native's words and gives null. */
  async #library(command: LibraryCommand): Promise<LibraryReply | null> {
    try {
      return await this.#call("library", { command });
    } catch (error) {
      this.#say(refusalOf(error));
      return null;
    }
  }

  async selectSpace(id: string): Promise<void> {
    if (id === this.library.currentSpaceId) return;
    await this.#library({ kind: "selectSpace", id });
  }

  /** Shows the next or the previous space, as a swipe does; false at either end. */
  async stepSpace(forward: boolean): Promise<boolean> {
    const spaces = this.library.spaces;
    const at = spaces.findIndex((space) => space.id === this.library.currentSpaceId);
    const next = spaces[at + (forward ? 1 : -1)];
    if (at < 0 || !next) return false;
    await this.selectSpace(next.id);
    return true;
  }

  /** Opens the space sheet to make a space, or to edit space `id`. */
  editSpace(id: string | null): void {
    this.editing = id;
    this.#over("space");
  }

  /**
   * Makes the space the sheet edits, or saves its name, look and, when given,
   * its privacy choices and its sign-ins (null: Main). A privacy choice never
   * reloads a page. Other sign-ins for a space with open tabs ask first: the
   * sheet stays until the person answers.
   */
  async saveSpace(
    name: string,
    look: SpaceLook,
    login?: string | null,
    protection?: RoomProtection,
  ): Promise<boolean> {
    const id = this.editing;
    if (id === null) {
      const reply = await this.#library({
        kind: "createSpace",
        name,
        look,
        ...(login ? { login } : {}),
      });
      if (reply?.kind !== "created") return false;
      if (protection && !(await this.#protect(reply.id, {}, protection))) return false;
      this.close();
      // A new space is shown at once, as on the Mac.
      await this.selectSpace(reply.id);
      return true;
    }
    const space = this.library.spaces.find((each) => each.id === id);
    if (!space) {
      this.close();
      return false;
    }
    if (name.trim() !== space.name && !(await this.#library({ kind: "renameSpace", id, name })))
      return false;
    if (!sameLook(look, space.look) && !(await this.#library({ kind: "setSpaceLook", id, look })))
      return false;
    if (protection && !(await this.#protect(id, space.protection ?? {}, protection))) return false;
    if (login !== undefined && login !== (space.login ?? null)) {
      const reply = await this.#library({ kind: "setSpaceLogin", id, login });
      if (!reply) return false;
      if (reply.kind === "asksReload") {
        this.ask = { kind: "spaceLogin", id, login, ask: reply.ask };
        this.#over("ask");
        return false;
      }
    }
    this.close();
    return true;
  }

  /** Sends each privacy choice the editor changed, one at a time; false at the first refused. */
  async #protect(id: string, before: RoomProtection, after: RoomProtection): Promise<boolean> {
    for (const [option, choice] of changedChoices(this.library, before, after)) {
      if (!(await this.#library({ kind: "setSpaceProtection", id, option, choice }))) return false;
    }
    return true;
  }

  /**
   * Turns strict off for one room, from the page menu: the room's own
   * choice becomes Off. Nothing reloads; its pages' next loads follow.
   * Gives whether the Mac took it (a refusal shows native's words).
   */
  async turnOffStrict(id: string): Promise<boolean> {
    return (
      (await this.#library({ kind: "setSpaceProtection", id, option: "strict", choice: "off" })) !==
      null
    );
  }

  /**
   * Asks before a room lets go of the privacy settings this device kept
   * after the Mac stopped sending them: its pages then get the app settings.
   */
  askUseAppProtection(id: string): void {
    const space = this.library.spaces.find((each) => each.id === id);
    if (!space?.held?.length) return;
    this.ask = { kind: "appProtection", id, name: space.name };
    this.#over("ask");
  }

  /** Makes a set of sign-ins; native makes its id. Gives the id, or null when refused. */
  async createLoginSet(name: string): Promise<string | null> {
    const reply = await this.#library({ kind: "createLoginSet", name });
    return reply?.kind === "created" ? reply.id : null;
  }

  async renameLoginSet(id: string, name: string): Promise<boolean> {
    return (await this.#library({ kind: "renameLoginSet", id, name })) !== null;
  }

  /** Asks before deleting a set no space uses, with every sign-in it holds. */
  askDeleteLoginSet(id: string): void {
    const set = loginSetsOf(this.library).find((each) => each.id === id);
    if (!set || set.spaceIds.length) return;
    this.ask = { kind: "deleteLogins", id, name: set.name };
    this.#over("ask");
  }

  /**
   * Lets a tab whose space waits for sign-ins this device lacks open with
   * Main sign-ins instead, with the rest of its space; native asks first.
   */
  async useMainSignIns(tabId: string): Promise<void> {
    const reply = await this.#library({ kind: "useMainSignIns", tabId });
    if (reply?.kind === "asksReload") {
      this.ask = { kind: "useMain", tabId, ask: reply.ask };
      this.#over("ask");
    }
  }

  /** Goes on with what the ask sheet asked about. */
  async confirmAsk(): Promise<void> {
    const ask = this.ask;
    this.close();
    if (!ask) return;
    if (ask.kind === "moveTab") {
      await this.#moveTab(ask.tabId, ask.ask.spaceId, true);
    } else if (ask.kind === "spaceLogin") {
      // The editor's other changes are saved: it closes with this one.
      if (this.sheet === "space") this.close();
      await this.#library({ kind: "setSpaceLogin", id: ask.id, login: ask.login, confirmed: true });
    } else if (ask.kind === "useMain") {
      await this.#library({ kind: "useMainSignIns", tabId: ask.tabId, confirmed: true });
    } else if (ask.kind === "appProtection") {
      await this.#library({ kind: "useAppProtection", id: ask.id });
    } else {
      await this.#library({ kind: "deleteLoginSet", id: ask.id });
    }
  }

  /** Moves a tab; native asks first when the space uses other sign-ins. */
  async #moveTab(tabId: string, spaceId: string, confirmed: boolean): Promise<void> {
    const reply = await this.#library({ kind: "moveTab", tabId, spaceId, confirmed });
    if (reply?.kind === "asksReload") {
      this.ask = { kind: "moveTab", tabId, ask: reply.ask };
      this.#over("ask");
    }
  }

  /** Moves a space one place earlier or later. */
  async moveSpace(id: string, later: boolean): Promise<void> {
    const spaces = this.library.spaces;
    const at = spaces.findIndex((space) => space.id === id);
    if (at < 0 || (later ? at >= spaces.length - 1 : at === 0)) return;
    const before = later ? (spaces[at + 2]?.id ?? null) : spaces[at - 1]!.id;
    await this.#library({ kind: "reorderSpace", id, before });
  }

  /** Deletes a space, asking first when the delete spreads or takes pages and tabs with it. */
  async deleteSpace(id: string): Promise<void> {
    const reply = await this.#library({ kind: "checkDeleteSpace", id });
    if (reply?.kind !== "warning") return;
    if (asksToConfirm(reply.warning)) {
      this.warning = reply.warning;
      this.#over("confirm");
      return;
    }
    await this.#library({ kind: "deleteSpace", id });
  }

  /** Removes an Essential or kept page, asking first when the removal spreads. */
  async removeItem(id: string): Promise<void> {
    const reply = await this.#library({ kind: "checkRemoveItem", id });
    if (reply?.kind !== "warning") return;
    if (asksToConfirm(reply.warning)) {
      this.warning = reply.warning;
      this.#over("confirm");
      return;
    }
    await this.#library({ kind: "removeItem", id });
  }

  /** Makes the delete the confirm sheet asked about. */
  async confirmDelete(): Promise<void> {
    const warning = this.warning;
    if (!warning || warning.refusal) {
      this.close();
      return;
    }
    const target = warning.target;
    this.close();
    // The editor of a space that is gone has nothing left to edit.
    if (target.kind === "space" && this.sheet === "space") this.close();
    await this.#library(
      target.kind === "space"
        ? { kind: "deleteSpace", id: target.id }
        : { kind: "removeItem", id: target.id },
    );
  }

  /** Keeps tab `id`'s page as an Essential of the space shown; the tab becomes its tab. */
  async keepTab(id: string, shelf: Shelf = "essentials"): Promise<void> {
    const tab = this.state.tabs.find((each) => each.id === id);
    if (!tab || isBlank(tab.url) || tab.private) return;
    const reply = await this.#library({
      kind: "addItem",
      url: tab.url,
      title: tab.title,
      shelf,
      spaceId: this.library.tabSpaces[id] ?? this.library.currentSpaceId,
      tabId: id,
    });
    if (reply?.kind === "created") this.#say(copy.keptIn(shelf, this.#spaceName(id)));
  }

  /** Opens an Essential or kept page: its tab when one is open. */
  async openItem(id: string): Promise<void> {
    this.#closeAll();
    await this.#library({ kind: "openItem", id });
  }

  /** Opens the sheet that moves a tab or a kept page to another space. */
  startMove(moving: Moving): void {
    this.moving = moving;
    this.#over("move");
  }

  async moveTo(spaceId: string): Promise<void> {
    const moving = this.moving;
    this.close();
    if (!moving) return;
    if (moving.kind === "tab") {
      await this.#moveTab(moving.id, spaceId, false);
      return;
    }
    await this.#library({ kind: "moveItem", id: moving.id, spaceId, shelf: moving.shelf });
  }

  /** Opens another device's tab here, in the space shown. */
  async openRemote(url: string, title: string): Promise<void> {
    this.#closeAll();
    await this.#library({ kind: "openRemoteTab", url, title });
  }

  /**
   * Says a view of the other devices' tabs is showing: native syncs now and,
   * while one shows, every 15 seconds. Call what it returns when it goes.
   */
  watchDevices(): () => void {
    if (this.#watching++ === 0) void this.#tellWatching(true);
    let done = false;
    return () => {
      if (done) return;
      done = true;
      if (--this.#watching === 0) void this.#tellWatching(false);
    };
  }

  async #tellWatching(watching: boolean): Promise<void> {
    if (this.#disposed) return;
    try {
      await this.#call("sync_devices_watch", { watching });
    } catch {
      // The list shows what the last sync brought; the regular one goes on.
    }
  }

  toggleDevice(id: string): void {
    this.folded = { ...this.folded, [id]: !this.folded[id] };
  }

  async setCarefulDeletes(careful: boolean): Promise<void> {
    await this.#library({ kind: "setCarefulDeletes", careful });
  }

  async restoreRemoved(entry: number): Promise<boolean> {
    return (await this.#library({ kind: "restoreTrash", entry })) !== null;
  }

  #spaceName(tabId: string): string {
    const id = this.library.tabSpaces[tabId] ?? this.library.currentSpaceId;
    return this.library.spaces.find((space) => space.id === id)?.name ?? "";
  }

  async #saveSettings(settings: Settings): Promise<void> {
    await this.#attempt(() => this.#call("settings_set", { settings }));
  }

  /** What native asks when a keyboard shortcut runs; see {@link ChromeCommand}. */
  #command(command: ChromeCommand): void {
    switch (command) {
      case "address":
        this.showAddress();
        break;
      case "newTab":
        this.startNewTab();
        break;
      case "newPrivateTab":
        this.startNewTab(true);
        break;
      case "toggleSidebar":
        void this.toggleSidebar();
        break;
      case "tabs":
      case "history":
      case "settings":
        this.open(command);
        break;
      case "closeSheet":
        this.close();
        break;
      case "screenshot":
        this.#offerEvent({
          type: "screenshot",
          at: this.#clock.now(),
          // Not over a sheet, which would hide it, nor while a report is written.
          allowed: this.state.settings.reportAfterScreenshot !== false && this.sheet === null,
        });
        break;
    }
  }

  /** Takes native's state. A pairing that starts brings Settings forward, where its code shows. */
  #project(state: State): void {
    const started = !this.state.sync.pairing && !!state.sync.pairing;
    this.state = state;
    const kept = keptPreviews(this.previews, state.tabs);
    if (Object.keys(kept).length !== Object.keys(this.previews).length) this.previews = kept;
    if (started) this.sheet = "settings";
  }

  #call<C extends Command>(command: C, args: Args<C>): Promise<Reply<C>> {
    return this.#transport.invoke(command, args);
  }

  /** Runs `work`; a refusal shows native's own words. */
  async #refusable(work: () => Promise<unknown>): Promise<void> {
    try {
      await work();
    } catch (error) {
      this.#say(refusalOf(error));
    }
  }

  async #attempt(work: () => Promise<unknown>): Promise<boolean> {
    try {
      await work();
      return true;
    } catch {
      this.#say(copy.failed);
      return false;
    }
  }

  #say(message: string): void {
    if (this.#disposed) return;
    clearTimeout(this.#noticeTimer);
    this.notice = message;
    this.#noticeTimer = setTimeout(() => (this.notice = null), NOTICE_MS);
  }
}
