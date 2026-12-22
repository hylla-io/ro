import {
  Airplane01Icon,
  Book02Icon,
  Briefcase01Icon,
  BulbIcon,
  Camera01Icon,
  CodeIcon,
  Coffee01Icon,
  Dumbbell01Icon,
  FavouriteIcon,
  GameController01Icon,
  Globe02Icon,
  Home01Icon,
  Leaf01Icon,
  Moon02Icon,
  Mortarboard01Icon,
  MusicNote01Icon,
  PaintBoardIcon,
  Rocket01Icon,
  ShoppingBag01Icon,
  StarIcon,
} from "@hugeicons/core-free-icons";
import type { IconSvgElement } from "@hugeicons/svelte";
import { copy } from "../copy";
import { isAppletUrl } from "./applets";
import type {
  DeleteWarning,
  DeviceTabs,
  LibraryState,
  LoginSetView,
  ReloadAsk,
  RemoteTab,
  SpaceLook,
  SpaceView,
  Tab,
} from "../ipc";

/*
 * Spaces as the chrome draws them, as plain data: which tabs a space shows,
 * which of another device's tabs belong to it, a space's mark, and the words
 * of a delete's confirm. Native owns every rule; this only reads its state.
 */

/** The Mac's curated space symbols, in the order it stores their index. */
export const SPACE_SYMBOLS: readonly IconSvgElement[] = [
  Globe02Icon,
  Briefcase01Icon,
  Home01Icon,
  CodeIcon,
  PaintBoardIcon,
  Book02Icon,
  Mortarboard01Icon,
  MusicNote01Icon,
  Camera01Icon,
  GameController01Icon,
  Coffee01Icon,
  Leaf01Icon,
  FavouriteIcon,
  StarIcon,
  Rocket01Icon,
  Airplane01Icon,
  ShoppingBag01Icon,
  Dumbbell01Icon,
  BulbIcon,
  Moon02Icon,
];

/** Hues a space can wear, shared with the Mac's profile colours; 0 is none. */
export const SPACE_COLORS = 10;

/** A space's hue, 0 when it has none or one this build does not know. */
export function hueOf(look: SpaceLook): number {
  const color = look.color ?? 0;
  return Number.isInteger(color) && color > 0 && color < SPACE_COLORS ? color : 0;
}

/** What marks a space: its symbol, its emoji, or the first letter of its name. */
export function markOf(
  space: Pick<SpaceView, "name" | "look">,
): { symbol: IconSvgElement } | { text: string } {
  const icon = space.look.icon;
  if (icon && "symbol" in icon) return { symbol: SPACE_SYMBOLS[icon.symbol] ?? SPACE_SYMBOLS[0]! };
  if (icon && "emoji" in icon) return { text: icon.emoji };
  const first = [...space.name.trim()][0];
  return { text: first ? first.toUpperCase() : "·" };
}

/** Whether two looks are the same: what the editor compares before it saves. */
export function sameLook(a: SpaceLook, b: SpaceLook): boolean {
  return JSON.stringify(normal(a)) === JSON.stringify(normal(b));
}

function normal(look: SpaceLook): SpaceLook {
  return { icon: look.icon ?? null, color: look.color ?? 0, theme: look.theme ?? null };
}

/** The space tab `id` shows in: its own, else the space shown. */
export function spaceOfTab(library: LibraryState, id: string): string | null {
  return library.tabSpaces[id] ?? library.currentSpaceId;
}

/** This device's tabs that browse: every tab but the applets', which sit beside the spaces. */
export function browsingTabs(tabs: readonly Tab[]): Tab[] {
  return tabs.filter((tab) => !isAppletUrl(tab.url));
}

/** This device's tabs in a space, in order; every tab while there is no space. Never an applet's. */
export function tabsInSpace(
  tabs: readonly Tab[],
  library: LibraryState,
  space: string | null,
): Tab[] {
  const browsing = browsingTabs(tabs);
  if (space === null) return browsing;
  return browsing.filter((tab) => spaceOfTab(library, tab.id) === space);
}

/** A space's tabs that show as tabs: not those its Essentials and kept pages show. */
export function openTabsInSpace(
  tabs: readonly Tab[],
  library: LibraryState,
  space: string | null,
): Tab[] {
  return tabsInSpace(tabs, library, space).filter((tab) => !library.tabItems[tab.id]);
}

/** Another device's tabs listed in each space before "Show all", as on the Mac. */
export const FIRST_REMOTE_TABS = 5;

/** One space's share of another device's tabs; `id` is null for "Other". */
export type RemoteGroup = { id: string | null; name: string; tabs: RemoteTab[] };

/**
 * Every one of another device's tabs, grouped by the shared space it is in
 * there: the space shown first, then the other spaces in library order, then
 * "Other" for a tab whose space is not named or not known here (an older
 * build, or a space deleted since). A space with none of its tabs is left
 * out; each group keeps the device's own order.
 */
export function remoteTabsBySpace(
  device: DeviceTabs,
  library: LibraryState,
  current: string | null,
): RemoteGroup[] {
  const bySpace = new Map<string, RemoteTab[]>(library.spaces.map((space) => [space.id, []]));
  const other: RemoteTab[] = [];
  for (const tab of device.tabs) {
    const shelf = tab.spaceId ? bySpace.get(tab.spaceId) : undefined;
    (shelf ?? other).push(tab);
  }
  const ordered = [...library.spaces].sort(
    (a, b) => Number(b.id === current) - Number(a.id === current),
  );
  const groups: RemoteGroup[] = ordered
    .map((space) => ({ id: space.id, name: space.name, tabs: bySpace.get(space.id) ?? [] }))
    .filter((group) => group.tabs.length > 0);
  if (other.length) groups.push({ id: null, name: copy.otherSpace, tabs: other });
  return groups;
}

/** A device not heard from for longer than this, in seconds, shows as out of date. */
const STALE_AFTER = 600;

/** Whether a device's tabs are out of date: not heard from for more than ten minutes. */
export function isStale(seen: number | null, now: number): boolean {
  return seen !== null && now - seen > STALE_AFTER;
}

/** When a device was last heard of: the Mac's tabs are as old as the last exchange. */
export function seenAt(device: DeviceTabs, library: LibraryState): number | null {
  return device.lastSeen ?? library.sync.lastExchangeAt ?? null;
}

/** Whether a delete asks first: when it spreads, when it is refused, or when a space takes pages or tabs with it. */
export function asksToConfirm(warning: DeleteWarning): boolean {
  if (warning.refusal || warning.spreads) return true;
  return warning.target.kind === "space" && (warning.items > 0 || warning.tabsHere > 0);
}

/** The words of a delete's confirm; `confirm` is null when the delete is refused. */
export function deleteWording(warning: DeleteWarning): {
  title: string;
  lines: string[];
  confirm: string | null;
} {
  const target = warning.target;
  if (target.kind === "space") {
    if (warning.refusal === "lastSpace")
      return { title: copy.cannotDelete(target.name), lines: [copy.lastSpace], confirm: null };
    if (warning.refusal === "notEmpty")
      return {
        title: copy.cannotDelete(target.name),
        lines: [copy.notEmpty(warning.items, warning.tabsHere)],
        confirm: null,
      };
    const lines: string[] = [];
    if (warning.spreads) lines.push(copy.spreadsTo(warning.devices));
    const contents = copy.spaceContents(warning.items, warning.tabsHere);
    if (contents) lines.push(contents);
    if (warning.spreads) lines.push(copy.restoreHint(warning.restoreDays));
    return { title: copy.deleteSpaceTitle(target.name), lines, confirm: copy.deleteSpace };
  }
  const name = target.title.trim() || target.url;
  const lines: string[] = [];
  if (warning.spreads) {
    lines.push(copy.spreadsTo(warning.devices));
    lines.push(copy.restoreHint(warning.restoreDays));
  }
  return { title: copy.removeItemTitle(name, target.shelf), lines, confirm: copy.remove };
}

/** The sign-in sets the chrome offers: none while the Mac takes none. */
export function loginSetsOf(library: LibraryState): LoginSetView[] {
  return library.takesLogins ? (library.logins ?? []) : [];
}

/** Whether a tab waits for its space's sign-ins, which this device does not
 *  have while the Mac sends none: it shows a message, not its page. */
export function waitsForSignIns(library: LibraryState, tab: string): boolean {
  return library.waitingTabs?.includes(tab) ?? false;
}

/** The names of the spaces that use a set, in order. */
export function spacesUsing(set: LoginSetView, library: LibraryState): string[] {
  return set.spaceIds
    .map((id) => library.spaces.find((space) => space.id === id)?.name)
    .filter((name): name is string => name !== undefined);
}

/** A space's sign-ins in words, for its row's description; null for Main. */
export function signInsOf(space: Pick<SpaceView, "login">, library: LibraryState): string | null {
  if (!space.login) return null;
  const set = loginSetsOf(library).find((each) => each.id === space.login);
  return set ? copy.signInsOf(set.name) : null;
}

/**
 * What the chrome asks before a change native held: a tab moving to a space
 * with other sign-ins, a space taking other sign-ins while its tabs are open,
 * a waiting space taking Main sign-ins, or deleting a set and every sign-in
 * it holds.
 */
export type Ask =
  | { kind: "moveTab"; tabId: string; ask: ReloadAsk }
  | { kind: "spaceLogin"; id: string; login: string | null; ask: ReloadAsk }
  | { kind: "useMain"; tabId: string; ask: ReloadAsk }
  | { kind: "deleteLogins"; id: string; name: string }
  | { kind: "appProtection"; id: string; name: string };

/** The words of an ask: its title, what it says, its button, and whether that button destroys. */
export function askWording(ask: Ask): {
  title: string;
  lines: string[];
  confirm: string;
  danger: boolean;
} {
  switch (ask.kind) {
    case "moveTab":
      return {
        title: copy.moveAskTitle(ask.ask.spaceName),
        lines: [copy.moveAskBody],
        confirm: copy.move,
        danger: false,
      };
    case "spaceLogin":
      return {
        title: copy.loginAskTitle(ask.ask.spaceName),
        lines: [copy.loginAskBody(ask.ask.tabs)],
        confirm: copy.change,
        danger: false,
      };
    case "useMain":
      return {
        title: copy.useMainAskTitle(ask.ask.spaceName),
        lines: [copy.useMainAskBody(ask.ask.tabs)],
        confirm: copy.useMain,
        danger: false,
      };
    case "deleteLogins":
      return {
        title: copy.deleteSignInsTitle,
        lines: [copy.deleteSignInsBody, copy.deleteSignInsSpread(ask.name)],
        confirm: copy.delete,
        danger: true,
      };
    case "appProtection":
      return {
        title: copy.useAppProtectionAskTitle(ask.name),
        lines: [copy.useAppProtectionAskBody],
        confirm: copy.useAppProtectionConfirm,
        danger: false,
      };
  }
}
