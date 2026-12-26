import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

/*
 * The chrome's contract with the ro-mobile crate. These types mirror its
 * serde (camelCase) structs by hand, because the mobile crate is not part of
 * the desktop binding export. Timestamps are Unix seconds, as the store keeps
 * them. Every command is named here once; nothing else in the chrome invokes.
 */

export type SearchEngine = "duckduckgo" | "google";

export type Tab = {
  id: string;
  url: string;
  title: string;
  loading: boolean;
  /** 0 to 1 while loading. */
  progress: number;
  canGoBack: boolean;
  canGoForward: boolean;
  private: boolean;
  /** Why the last load failed; native hides the page view while it is set. */
  error?: string | null;
  /** A page without https its room warns about, which the tab did not open:
   *  its address. Native hides the page view while it is set. */
  notPrivate?: string | null;
};

/**
 * A pairing the person confirmed that the Mac has not approved yet, or one
 * that just ended unapproved. While it shows, the device is not paired.
 */
type PairingStatus = {
  /** Asking the Mac (no code yet), waiting for approval, or ended. */
  stage: "asking" | "waiting" | "ended";
  macName: string;
  /** The six digits the Mac shows too, spaced: "472 915". */
  code?: string | null;
  message: string;
  /** Why the last ask did not reach the Mac, while it goes on asking. */
  problem?: string | null;
};

/**
 * Why native did not keep a name for this device: nothing but spaces, more
 * than 40 characters, or a line break or another character that does not
 * show. The rules live in Rust (`ro_sync::identity::chosen_name`).
 */
export type DeviceNameRefusal = "empty" | "too_long" | "hidden";

type SyncStatus = {
  /** True only once the Mac approved this device. */
  paired: boolean;
  enabled: boolean;
  lastSyncAt?: number | null;
  lastError?: string | null;
  macName?: string | null;
  pairing?: PairingStatus | null;
  /**
   * Every device of the household, as its record lists them, once the Mac
   * shares it; absent before, and with a Mac from before.
   */
  household?: HouseholdDevice[];
  /**
   * The Mac this device is paired with is now in another group: pair
   * again. Absent when false.
   */
  groupChanged?: boolean;
  /** The group's first computer is another one than the one paired here. */
  moved?: GroupMoved | null;
  /** Two computers say that they are the group's first one. */
  split?: GroupSplit | null;
  /** The Mac answers, but did not prove that it is still the first computer. */
  unproven?: boolean;
  /** An older ro moved the group, in a form this one cannot check. Absent when false. */
  movedByOlder?: boolean;
};

/** The group's first computer is another one than the one paired here. */
export type GroupMoved = {
  /** The first computer's name, when this device knows it. */
  name?: string | null;
  /**
   * Its person did not keep this device. False: this device looks for it and
   * pairs with it by itself.
   */
  out: boolean;
  /** This device looks for it for more than a day. Absent when false. */
  long?: boolean;
};

/** Two computers that say they are the group's first one, by name where known. */
export type GroupSplit = {
  /** The one this device goes by now. */
  followed?: string | null;
  other?: string | null;
};

/** What typing a recovery code did, of a device that heard of two first computers. */
export type FirstChoice =
  "switched" | "kept" | "looking" | "character" | "length" | "slip" | "replaced" | "wrong";

/** One device as Settings › Your devices lists it. */
export type HouseholdDevice = {
  id: string;
  /** The name it says, or the one it was linked under. */
  name?: string | null;
  /** What it says it is: "mac", "windows", "linux", "iPhone", "iPad". */
  kind?: string | null;
  /** It is this device. */
  thisDevice: boolean;
  /** It keeps the rooms: this device gets rooms and tabs from it. */
  keepsRooms: boolean;
  /** When the Mac last heard from it, in Unix seconds, where the Mac said. */
  lastSeen?: number | null;
  /** The name of the computer that introduced this device to it. */
  knownThrough?: string | null;
  /** It is the group's first computer: devices are added and removed there. */
  first: boolean;
  /**
   * The name is one it gave itself, which no one this phone trusts gave:
   * the list says it as its claim. Absent when false.
   */
  callsItself?: boolean;
};

/** How a page shares the screen with the navigation. */
export type PageLayoutMode = "whole" | "standard";

export type Settings = {
  searchEngine: SearchEngine;
  contentBlocking: boolean;
  /** Whole screen: the bars go away and a floating button brings them back. */
  pageLayout: PageLayoutMode;
  /** Pages are sent the Global Privacy Control signal (iOS and iPadOS 27). */
  globalPrivacyControl: boolean;
  /** Tracking codes are removed from addresses opened from another site; off unless turned on. */
  removeTrackingCodes: boolean;
  /** App setting: rooms that use it round the page size. Native always sends it; off unless turned on. */
  roundPageSize?: boolean;
  /** App setting: rooms that use it are strict. Native always sends it; off unless turned on. */
  strictRooms?: boolean;
  /** App setting: rooms that use it block cookie banners. Native always sends it; off unless turned on. */
  blockCookieBanners?: boolean;
  /** Copy link and Share hand on addresses without tracking codes; on unless turned off. */
  copyCleanLinks: boolean;
  /** After a screenshot, a bar offers a fault report. On unless turned off; absent from an older native. */
  reportAfterScreenshot?: boolean;
  /** Apple's fraudulent-website warning. On unless turned off; absent from an older native. */
  fraudWarnings?: boolean;
  /** App setting: rooms that use it warn before a page without https. Off unless turned on; absent from an older native. */
  httpsWarning?: boolean;
};

/** The address to copy or share, and whether tracking codes were taken out of it. */
export type LinkClean = { clean: string; changed: boolean };

export type State = {
  tabs: Tab[];
  activeId: string | null;
  sync: SyncStatus;
  settings: Settings;
  /**
   * In the whole-screen layout, the person asked for the navigation (the
   * floating button, a shortcut). The chrome also shows it while no page
   * shows or a sheet is open.
   */
  navigation: boolean;
  /** What this device is ("iPhone", "iPad"), as the system says. */
  device?: string | null;
  /** The name this device shows: the one its person chose, or else what it is. */
  deviceName?: string | null;
  /** Up to four tabs sharing the page area on an iPad, while there are. */
  split?: SplitView | null;
  /** Where one more pane could go beside the tab in front (iPad). */
  splitRoom?: SplitRoom;
  /** Where ad and tracker blocking stands; absent means ready. */
  blocker?: BlockerStatus;
};

/**
 * Ad and tracker blocking: on with its rule list attached ("ready"), turned
 * off, its list being made ("preparing": native holds page loads until it is
 * attached), past that wait ("late": the list is still being made, pages
 * open without it until it is ready; it can be tried again), or failed
 * (pages open without it; it can be tried again).
 */
export type BlockerStatus = "ready" | "off" | "preparing" | "late" | "failed";

/**
 * The panes: their tabs in reading order (left before right, top before
 * bottom), and whether they show. They show while one of their tabs is in
 * front (the focused pane) and the window holds every pane; otherwise the
 * tab in front fills the page area alone, an applet the whole screen.
 */
type SplitView = {
  panes: string[];
  shown: boolean;
  /** Where each pane shows in the window while they show, in CSS px. */
  rects?: PaneRect[];
};

/** One pane's place in the window. */
type PaneRect = { id: string; x: number; y: number; width: number; height: number };

/** Whether one more pane fits beside (side by side) or below (stacked) the tab in front. */
type SplitRoom = { beside: boolean; below: boolean };

/**
 * One site's icon: the fixed 32x32 RGBA raster, base64, that the page itself
 * decoded. The chrome paints it as pixels and never loads a page's image.
 */
export type PageIcon = { origin: string; revision: string; rgba: string };

/**
 * A tab's page as it last looked: a small JPEG `data:` URL native made from
 * its own snapshot of the page. No image: the tab has none now (it closed).
 */
export type TabPreview = { id: string; image?: string | null };

export type HistoryEntry = {
  id: number;
  url: string;
  title: string;
  visitedAt: number;
};

/* Spaces, mirrored from the crate's library_contract.rs. */

/** A space's mark: one of the Mac's curated symbols by index, or an emoji. */
export type SpaceIcon = { symbol: number } | { emoji: string };
/** A theme of the space's own, kept as the Mac sent it. */
type SpaceTheme = { preset: string } | { custom: string };
/** A space's icon, hue (0 to 9, 0 none) and theme, in the Mac's own shape. */
export type SpaceLook = { icon?: SpaceIcon | null; color?: number; theme?: SpaceTheme | null };

/** Where a kept page sits in its space. */
export type Shelf = "essentials" | "pinned";

/** An Essential or kept tab. */
export type ItemView = {
  id: string;
  url: string;
  title: string;
  /** The Mac folder it is kept in; shown only. */
  folder?: string | null;
  /** Made here and not yet confirmed by the Mac. */
  pending: boolean;
};

/** A protection option a room may set, by its name in the sync document. */
export type ProtectionOption =
  | "round_page_size"
  | "strict"
  | "tracking_codes"
  | "cookie_banners"
  | "https_warning"
  | "forget_on_quit";

/** A room's choice for one option: the app setting, or its own. */
export type ProtectionChoice = "inherit" | "on" | "off";

/** A room's own choices, by option name; a missing option uses the app setting. */
export type RoomProtection = Partial<Record<ProtectionOption, ProtectionChoice>>;

/** What a page in a room gets: each option, plus the two strict adds, on or off. */
type EffectiveProtection = Record<
  Exclude<ProtectionOption, "forget_on_quit"> | "referrer_cut" | "gpc_forced",
  boolean
>;

export type SpaceView = {
  id: string;
  name: string;
  look: SpaceLook;
  essentials: ItemView[];
  pinned: ItemView[];
  /** This device's open tabs in the space. */
  tabCount: number;
  /** The sign-in set its pages use; none: Main. */
  login?: string | null;
  /** The room's own privacy choices; absent: every option uses the app setting. */
  protection?: RoomProtection;
  /** What its pages get with the app settings. */
  effective?: EffectiveProtection;
  /** Options the Mac no longer sends, whose last choice this device keeps. */
  held?: ProtectionOption[];
  /** Which computer runs the room's agent work, as the Mac said last; absent
   *  while none is named or there is one computer. Shown only. */
  runsOn?: RoomRunsOn | null;
};

/** Which computer runs a room's agent work, by name, as the Mac sends it. */
export type RoomRunsOn = {
  space: string;
  on: string;
  /** "mac", "windows" or "linux", when it said. */
  kind?: string | null;
  /** "usual", "none" or "order"; a word this build does not know shows nothing. */
  fallback: string;
  /** For "order": the computers to try, by name, in order. */
  order?: string[];
  /** The room's key set, by name; absent: each computer's own keys. */
  keys?: string | null;
  /** The computers that hold that set's keys, by name. */
  keys_on?: string[];
  /** "ended": its key set ended, so its work waits for another choice.
   *  "unnamed": it uses a key set whose name does not read. "holder-unnamed":
   *  only a computer whose name does not read holds the keys. Absent
   *  otherwise; a word this build does not know shows nothing. */
  keys_state?: string | null;
  /** Those of these names the Mac did not give: what a computer calls itself,
   *  or what another computer called its key set. Absent from an older Mac. */
  claimed?: string[];
};

/** One named set of sign-ins: its own cookie store on each device. Only the name syncs. */
export type LoginSetView = {
  id: string;
  name: string;
  /** The spaces that use it, in order; it can be deleted only when none does. */
  spaceIds: string[];
};

/** An edit native held: open pages would reload with other sign-ins. Ask, then send it again confirmed. */
export type ReloadAsk = {
  spaceId: string;
  spaceName: string;
  /** Open tabs here that would reload. */
  tabs: number;
};

/** A tab open on another device. */
export type RemoteTab = {
  url: string;
  title: string;
  /** The shared space it is in there, when that device says. */
  spaceId?: string | null;
  /** The tab in front on that device. */
  active: boolean;
};

/** Another linked device, the Mac first, with what is open on it. */
export type DeviceTabs = {
  id: string;
  name: string;
  /** The device gave itself this name: said as its claim. */
  callsItself?: boolean;
  /** "Mac", "iPhone" or "iPad". */
  kind: string;
  /** When the Mac last heard from it; the Mac's own list is as old as the last exchange. */
  lastSeen?: number | null;
  tabs: RemoteTab[];
};

/** A record of what a synced delete removed, restorable for some days. */
export type TrashView = {
  id: number;
  removedAt: number;
  /** The device the delete came from. */
  by: string;
  kind: "space" | "item";
  name: string;
  url?: string | null;
  spaceName: string;
  /** Pages the record puts back. */
  count: number;
};

type LibrarySyncView = {
  /** Edits made here that the Mac has not answered yet. */
  pendingEdits: number;
  /** False when the Mac is from before shared spaces. */
  macSupported?: boolean | null;
  lastExchangeAt?: number | null;
  saveError?: string | null;
  /** Why the last exchange did not go through, in plain words. */
  lastError?: string | null;
};

export type LibraryState = {
  spaces: SpaceView[];
  currentSpaceId: string | null;
  /** This device's tabs by id, with the space each shows in; a tab missing shows in the current space. */
  tabSpaces: Record<string, string>;
  /** Tabs opened from an Essential or kept tab: tab id to item id. */
  tabItems: Record<string, string>;
  devices: DeviceTabs[];
  /** The careful mode, a setting every device shares. */
  carefulDeletes: boolean;
  /** What synced deletes removed, newest first. */
  trash: TrashView[];
  sync: LibrarySyncView;
  /** The Mac takes sign-in sets: only then are they offered. */
  takesLogins?: boolean;
  /** The sign-in sets, in order. */
  logins?: LoginSetView[];
  /** Tabs whose space's sign-ins are not available here: the Mac stopped
   *  sending sign-ins. Each shows a plain message, never its page with
   *  other sign-ins. */
  waitingTabs?: string[];
  /** Some space here waits for sign-ins this device lacks; unpairing
   *  removes them, so its confirm says so. */
  holdsSignIns?: boolean;
  /** The privacy options the Mac takes per room, in order: only these rows
   *  show. Empty or absent before linking and with an older Mac. */
  protectionOptions?: ProtectionOption[];
};

type DeleteTarget =
  | { kind: "space"; id: string; name: string }
  | {
      kind: "item";
      id: string;
      title: string;
      url: string;
      shelf: Shelf;
      spaceId: string;
      spaceName: string;
    };

/** What a delete would do, asked before it is made. */
export type DeleteWarning = {
  target: DeleteTarget;
  /** The delete would be refused: say why instead of asking. */
  refusal?: "lastSpace" | "notEmpty" | null;
  /** It removes the thing on every linked device: confirm first and say so. */
  spreads: boolean;
  carefulDeletes: boolean;
  /** The linked devices it reaches, by name, the Mac first. */
  devices: string[];
  /** Essentials and kept tabs a space holds. */
  items: number;
  /** This device's open tabs in a space; they close with it. */
  tabsHere: number;
  restoreDays: number;
};

export type LibraryCommand =
  | { kind: "state" }
  | { kind: "selectSpace"; id: string }
  | { kind: "createSpace"; name: string; look?: SpaceLook; login?: string | null }
  | { kind: "renameSpace"; id: string; name: string }
  | { kind: "setSpaceLook"; id: string; look: SpaceLook }
  | { kind: "reorderSpace"; id: string; before?: string | null }
  | { kind: "checkDeleteSpace"; id: string }
  | { kind: "deleteSpace"; id: string }
  | {
      kind: "addItem";
      url: string;
      title: string;
      shelf: Shelf;
      spaceId?: string | null;
      before?: string | null;
      tabId?: string | null;
    }
  | { kind: "moveItem"; id: string; spaceId: string; shelf: Shelf; before?: string | null }
  | { kind: "unkeepItem"; id: string }
  | { kind: "checkRemoveItem"; id: string }
  | { kind: "removeItem"; id: string }
  | { kind: "openItem"; id: string }
  | { kind: "moveTab"; tabId: string; spaceId: string; confirmed?: boolean }
  | { kind: "useMainSignIns"; tabId: string; confirmed?: boolean }
  | { kind: "setSpaceLogin"; id: string; login: string | null; confirmed?: boolean }
  | { kind: "setSpaceProtection"; id: string; option: ProtectionOption; choice: ProtectionChoice }
  | { kind: "useAppProtection"; id: string }
  | { kind: "createLoginSet"; name: string }
  | { kind: "renameLoginSet"; id: string; name: string }
  | { kind: "deleteLoginSet"; id: string }
  | { kind: "openRemoteTab"; url: string; title: string }
  | { kind: "setCarefulDeletes"; careful: boolean }
  | { kind: "restoreTrash"; entry: number };

export type LibraryReply =
  | { kind: "done" }
  | { kind: "unchanged" }
  | { kind: "created"; id: string }
  | { kind: "warning"; warning: DeleteWarning }
  | { kind: "state"; state: LibraryState }
  | { kind: "asksReload"; ask: ReloadAsk };

/** A paired applet as Settings shows it; times are epoch milliseconds. */
export type AppletInfo = {
  name: string;
  /** The applet server's name and port. */
  server: string;
  lastSyncAt?: number | null;
  lastError?: string | null;
  pendingEntries: number;
  pendingBlobs: number;
  syncing: boolean;
  /** A copy is on this device, so the applet opens offline. */
  ready: boolean;
  /** The icon the owner picked for it on this device; none: its own icon. */
  iconChoice?: AppletIconChoice | null;
  /** The hash of its own icon file, when its manifest names one; ask
   *  `applet_icon` again only when it changes. */
  iconHash?: string | null;
};

/** The icon and hue the owner picked for an applet: a space's look, less its theme. */
export type AppletIconChoice = { icon?: SpaceIcon | null; color?: number };

/** An applet's outside AI connection as Settings shows it: never its key. */
export type ConnectionInfo = {
  /** Short and lower-case; the applet's page asks for it by this name. */
  name: string;
  /** The https address and path prefix, such as https://api.openai.com/v1. */
  base: string;
  /** Tokens a day; 0: no cap. */
  tokenCap: number;
  /** Requests a day; 0: no cap. */
  requestCap: number;
  /** Today's use on this device. */
  usage?: ConnectionUsage;
};

/** One connection's use today on this device, against its caps. */
export type ConnectionUsage = {
  tokensToday: number;
  requestsToday: number;
  /** 0: no cap. */
  tokenCap: number;
  /** 0: no cap. */
  requestCap: number;
  /** Epoch ms of the next local midnight, when both counts go back to 0. */
  resetsAt: number;
};

/** The release, the system ("iOS 26.1") and the model ("iPhone17,1"): nothing more. */
export type ReportDevice = { version: string; system: string; model?: string | null };

/** A rect in CSS px from the window's top left. */
export type Cover = { x: number; y: number; width: number; height: number };

/** CSS px insets of the page area inside the window, and what is over it. */
export type PageLayout = {
  top: number;
  right: number;
  bottom: number;
  left: number;
  /** A full-screen sheet covers the page: native hides its page views. */
  overlay: boolean;
  /** The whole-screen layout: the page view fills the window. */
  whole: boolean;
  /** The bars show; the insets are their room. */
  navigation: boolean;
  /** A sheet that leaves the page partly visible: native cuts it out and dims the page. */
  cover: Cover | null;
  /**
   * The chrome's viewport, in CSS px. Native ignores it, but a new size makes
   * the layout new: native then places the page in its window's new bounds
   * even when every inset stayed the same (whole screen, bars away, turned).
   */
  width: number;
  height: number;
};

/** The command payloads, by command name: the arguments Tauri receives. */
type Commands = {
  mobile_bootstrap: [Record<string, never>, State];
  tab_open: [{ url: string | null; private: boolean }, string];
  tab_close: [{ id: string }, void];
  tab_activate: [{ id: string }, void];
  /** Opens a tab in a new pane beside the tab in front, which keeps its pane (iPad); it takes the focus. */
  tab_open_beside: [{ id: string }, void];
  /** Opens a tab in a new pane below the tab in front (iPad); it takes the focus. */
  tab_open_below: [{ id: string }, void];
  /** Ends the split; the focused pane stays, alone. */
  split_close: [Record<string, never>, void];
  /** Closes one pane; its tab stays open and the pane beside takes its room. */
  split_close_pane: [{ id: string }, void];
  tab_navigate: [{ id: string; input: string }, void];
  tab_back: [{ id: string }, void];
  tab_forward: [{ id: string }, void];
  tab_reload: [{ id: string }, void];
  tab_stop: [{ id: string }, void];
  tab_share: [{ id: string }, void];
  /** "Go back" on the notice before a page without https. */
  tab_leave_not_private: [{ id: string }, void];
  /** "Open anyway" on that notice: the host opens in the tab's room until the app closes. */
  tab_open_not_private: [{ id: string }, void];
  /** The address to copy: without tracking codes unless the person turned that off. */
  link_clean: [{ url: string }, LinkClean];
  tab_find: [{ id: string }, void];
  chrome_set_layout: [{ layout: PageLayout }, void];
  /** Shows or puts away the navigation in the whole-screen layout. */
  chrome_navigation: [{ shown: boolean }, void];
  history_search: [{ query: string; limit: number }, HistoryEntry[]];
  history_page: [{ before: number | null; limit: number }, HistoryEntry[]];
  history_forget: [{ urls: string[] }, void];
  history_clear: [{ start: number; end: number }, void];
  /** Starts pairing; the device is paired once the Mac approves it. */
  sync_pair: [{ link: string }, void];
  /** Forgets a pairing that waits for approval, or one that ended. */
  sync_pairing_cancel: [Record<string, never>, void];
  /** Opens the native camera scanner for the Mac's code. */
  sync_scan: [Record<string, never>, void];
  sync_unpair: [Record<string, never>, void];
  sync_choose_first: [{ code: string }, FirstChoice];
  /** Names this device; a refusal names the rule it broke ({@link DeviceNameRefusal}). */
  device_rename: [{ name: string }, void];
  sync_now: [Record<string, never>, SyncStatus];
  /** The Devices view opened or closed: open, it syncs now and every 15 seconds. */
  sync_devices_watch: [{ watching: boolean }, void];
  sync_set_enabled: [{ enabled: boolean }, void];
  settings_set: [{ settings: Settings }, void];
  /** Makes the blocker's rule list again after it failed or while it is late. */
  blocker_retry: [Record<string, never>, void];
  /** Opens the built-in Apple Pencil test page in a new tab; returns its id. */
  pencil_test_open: [Record<string, never>, string];
  /** Opens the built-in keyboard and trackpad test page in a new tab; returns its id. */
  keyboard_test_open: [Record<string, never>, string];
  /** What "Add device info" would add to a report: read on this device, sent nowhere. */
  report_device: [Record<string, never>, ReportDevice];
  /** Every site icon this device holds; new ones come by {@link Transport.onIcons}. */
  page_icons: [Record<string, never>, PageIcon[]];
  /** Every tab preview held; new ones and removals come by {@link Transport.onPreview}. */
  tab_previews: [Record<string, never>, TabPreview[]];
  /** Spaces, Essentials and other devices' tabs: one command, many kinds. */
  library: [{ command: LibraryCommand }, LibraryReply];
  applets_list: [Record<string, never>, AppletInfo[]];
  /** Checks a pasted applet pairing link; native then asks the person to confirm. */
  applet_pair: [{ link: string }, void];
  applet_sync_now: [{ name: string }, AppletInfo];
  /** Brings the applet to the front over the whole screen: its tab, else a new one; returns its id. */
  applet_open: [{ name: string }, string];
  /** Opens the applet beside the tab in front, as a pane, not the whole screen (iPad); returns its tab's id. */
  applet_open_beside: [{ name: string }, string];
  /** Opens the applet below the tab in front, as a pane (iPad); returns its tab's id. */
  applet_open_below: [{ name: string }, string];
  /** Removes the applet and every note it kept on this device. */
  applet_remove: [{ name: string }, void];
  /** The applet's own icon as a data: URL, shown only as an image; null when it has none. */
  applet_icon: [{ name: string }, string | null];
  /** Keeps the icon the owner picked for the applet here; null: its own icon again. */
  applet_set_icon: [{ name: string; choice: AppletIconChoice | null }, void];
  /** The applet's outside AI connections; never a key. */
  applet_connections_list: [{ name: string }, ConnectionInfo[]];
  /** Adds or changes a connection; a null key keeps the present one, and a
   *  cap left out (a day; 0: no cap) keeps the present one or the default. */
  applet_connection_save: [
    {
      applet: string;
      name: string;
      base: string;
      key: string | null;
      tokenCap?: number;
      requestCap?: number;
    },
    ConnectionInfo[],
  ];
  /** Removes a connection and its key. */
  applet_connection_remove: [{ applet: string; name: string }, ConnectionInfo[]];
};

export type Command = keyof Commands;
export type Args<C extends Command> = Commands[C][0];
export type Reply<C extends Command> = Commands[C][1];

/** The native event that carries the whole state after every change. */
const STATE_EVENT = "mobile://state";

/** The native event that carries the whole {@link LibraryState} after every change. */
const LIBRARY_EVENT = "mobile://library";

/** The native event that carries a short message to show as a notice. */
const NOTICE_EVENT = "mobile://notice";

/**
 * What native asks of the chrome when a hardware keyboard shortcut runs:
 * native owns the keys (they work while a page has focus), the chrome
 * opens its own sheets and sidebar.
 */
export type ChromeCommand =
  | "address"
  | "newTab"
  | "newPrivateTab"
  | "toggleSidebar"
  | "tabs"
  | "history"
  | "settings"
  | "closeSheet"
  /** The person took a screenshot while ro was in front; ro is not given the picture. */
  | "screenshot";

/** The native event that carries a {@link ChromeCommand}. */
const COMMAND_EVENT = "mobile://command";

/** The native event that carries the whole applet list after a pairing or a removal. */
const APPLETS_EVENT = "mobile://applets";

/** The native event that carries site icons new to the chrome. */
const ICONS_EVENT = "mobile://icons";

/** The native event that carries one tab's new preview, or its removal. */
const PREVIEW_EVENT = "mobile://preview";

/** How the chrome reaches native; a test or the browser preview supplies its own. */
export type Transport = {
  invoke<C extends Command>(command: C, args: Args<C>): Promise<Reply<C>>;
  /** Resolves once the listener is installed; the result removes it. */
  onState(handler: (state: State) => void): Promise<() => void>;
  /** The spaces and other devices, after every change. */
  onLibrary(handler: (library: LibraryState) => void): Promise<() => void>;
  /** Native's own notices, such as a pairing confirmed in a native dialog. */
  onNotice(handler: (message: string) => void): Promise<() => void>;
  /** Native's requests, such as Command-L or Command-T pressed. */
  onCommand(handler: (command: ChromeCommand) => void): Promise<() => void>;
  /** The paired applets, after a pairing or a removal. */
  onApplets(handler: (applets: AppletInfo[]) => void): Promise<() => void>;
  /** Site icons a page just gave. */
  onIcons(handler: (icons: PageIcon[]) => void): Promise<() => void>;
  /** A tab's page captured as it left the screen, or its preview gone. */
  onPreview(handler: (preview: TabPreview) => void): Promise<() => void>;
};

export function tauriTransport(): Transport {
  return {
    invoke: (command, args) => invoke(command, args),
    onState: (handler) => listen<State>(STATE_EVENT, (event) => handler(event.payload)),
    onLibrary: (handler) => listen<LibraryState>(LIBRARY_EVENT, (event) => handler(event.payload)),
    onNotice: (handler) => listen<string>(NOTICE_EVENT, (event) => handler(event.payload)),
    onCommand: (handler) => listen<ChromeCommand>(COMMAND_EVENT, (event) => handler(event.payload)),
    onApplets: (handler) => listen<AppletInfo[]>(APPLETS_EVENT, (event) => handler(event.payload)),
    onIcons: (handler) => listen<PageIcon[]>(ICONS_EVENT, (event) => handler(event.payload)),
    onPreview: (handler) => listen<TabPreview>(PREVIEW_EVENT, (event) => handler(event.payload)),
  };
}
