/*
 * What the sidebar and the space editor say about linked devices. English
 * only for now, like parts of Settings › Your devices (features/settings/lib/sync.ts): these
 * move to the message catalogs when sync is translated.
 */
export const devicesCopy = {
  heading: "Devices",
  groupLabel: "Tabs open on your other devices",
  tabsOf: (name: string) => `Tabs open on ${name}`,
  seen: (kind: string, when: string) => `${kind}, synced ${when}`,
  /** A device not heard from for a while: said in words, not only dimmed. */
  lastSeen: (kind: string, when: string) => `${kind}, last synced ${when}`,
  notSeen: (kind: string) => `${kind}, not synced yet`,
  /** The tabs of no shared space, after the spaces. */
  otherSpace: "Other",
  tabsIn: (name: string, space: string) => `Tabs open on ${name} in ${space}`,
  otherTabsOf: (name: string) => `Other tabs open on ${name}`,
  showAll: (count: number) => `Show all ${count}`,
  showAllIn: (count: number, space: string) => `Show all ${count} in ${space}`,
  showFewer: "Show fewer",
  showFewerIn: (space: string) => `Show fewer in ${space}`,
  noTabs: "No tabs open",
  open: (title: string, name: string) => `Open ${title} from ${name}`,
  inFront: "In front",
  spaceSpreads:
    "It is also deleted on your linked devices. For 30 days you can bring it back from Settings › Your devices, or from any of them.",
  undoEssentials: (title: string, count: number) =>
    count > 1
      ? `${count} pages removed from Essentials on all linked devices`
      : `${title} removed from Essentials on all linked devices`,
  undoPinned: (title: string, count: number) =>
    count > 1
      ? `${count} pages no longer kept on your linked devices`
      : `${title} no longer kept on your linked devices`,
  undoRemoved: (title: string, count: number) =>
    count > 1
      ? `${count} kept pages closed on all linked devices`
      : `${title} closed on all linked devices`,
  undo: "Undo",
  undoNamed: (line: string) => `Undo: ${line}`,
  undoFailed: "It could not be put back. Find it in Settings › Your devices.",
  dismiss: "Dismiss",
  untitled: "Page",
} as const;
