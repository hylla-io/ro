import type { SyncDeviceTab } from "$shared/ipc/bindings";

/** Rows a group shows before "Show all". */
export const FIRST_ROWS = 5;

/** A device not heard from for longer than this, in seconds, is not live. */
export const LIVE_FOR = 600;

/** A shared space as the groups name it. */
export type SpaceRef = { readonly id: string; readonly name: string };

/**
 * One group of a device's tabs. `space`: the tabs of one shared space.
 * `other`: tabs whose space is missing or not one of the shared spaces.
 * `all`: every tab of a device that names no shared space at all (an older
 * build), which has nothing to group by.
 */
export type TabGroup =
  | { kind: "space"; id: string; name: string; tabs: SyncDeviceTab[] }
  | { kind: "other"; tabs: SyncDeviceTab[] }
  | { kind: "all"; tabs: SyncDeviceTab[] };

/**
 * A device's tabs grouped by the space they are open in: `current` first,
 * then the other spaces in library order, then the tabs of no known space as
 * "other". Groups with no tabs are left out; each keeps the device's order.
 */
export function groupBySpace(
  tabs: readonly SyncDeviceTab[],
  current: string | null,
  spaces: readonly SpaceRef[],
): TabGroup[] {
  if (tabs.length === 0) return [];
  const bySpace = new Map<string, SyncDeviceTab[]>(spaces.map((space) => [space.id, []]));
  const other: SyncDeviceTab[] = [];
  for (const tab of tabs) {
    const group = tab.space === null ? undefined : bySpace.get(tab.space);
    if (group) group.push(tab);
    else other.push(tab);
  }
  if (other.length === tabs.length) return [{ kind: "all", tabs: [...tabs] }];
  const ordered = [
    ...spaces.filter((space) => space.id === current),
    ...spaces.filter((space) => space.id !== current),
  ];
  const groups: TabGroup[] = [];
  for (const space of ordered) {
    const group = bySpace.get(space.id);
    // A space listed twice is grouped once.
    if (!group?.length) continue;
    groups.push({ kind: "space", id: space.id, name: space.name, tabs: group });
    bySpace.delete(space.id);
  }
  if (other.length) groups.push({ kind: "other", tabs: other });
  return groups;
}

/** A device synced within `LIVE_FOR` of `now`; one never synced is not live. */
export function isLive(lastSeen: number | null, now: number): boolean {
  return lastSeen !== null && now - lastSeen <= LIVE_FOR;
}

/** The shape a device draws as, from the kind it reports. */
export function deviceShape(kind: string): "laptop" | "tablet" | "phone" {
  if (kind === "Mac") return "laptop";
  if (kind === "iPad") return "tablet";
  return "phone";
}

/** The host a tab's address names, for a second line; the address itself
 *  when it does not parse. */
export function hostOf(url: string): string {
  try {
    return new URL(url).host || url;
  } catch {
    return url;
  }
}

/** How long ago `then` was, in Unix seconds, as short words. */
export function seenAgo(then: number, now: number): string {
  const seconds = Math.max(0, now - then);
  if (seconds < 60) return "just now";
  if (seconds < 3600) return `${Math.floor(seconds / 60)} min ago`;
  if (seconds < 86_400) return `${Math.floor(seconds / 3600)} h ago`;
  const days = Math.floor(seconds / 86_400);
  return days === 1 ? "yesterday" : `${days} days ago`;
}
