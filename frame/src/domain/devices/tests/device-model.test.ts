import { describe, expect, test } from "vitest";
import type { SyncDeviceTab } from "$shared/ipc/bindings";
import {
  deviceShape,
  groupBySpace,
  hostOf,
  isLive,
  LIVE_FOR,
  seenAgo,
  type TabGroup,
} from "../device-model";

const tab = (url: string, space: string | null): SyncDeviceTab => ({
  url,
  title: url,
  space,
  active: false,
});

const spaces = [
  { id: "work", name: "Work" },
  { id: "play", name: "Play" },
  { id: "home", name: "Home" },
];

/** A group as one short line: its name and its tabs' urls. */
const short = (group: TabGroup) =>
  `${group.kind === "space" ? group.name : group.kind}: ${group.tabs.map((t) => t.url).join(" ")}`;

describe("groupBySpace", () => {
  const cases: {
    name: string;
    tabs: SyncDeviceTab[];
    current: string | null;
    want: string[];
  }[] = [
    {
      name: "known spaces: the current one first, then library order",
      tabs: [tab("a", "work"), tab("b", "home"), tab("c", "play"), tab("d", "work")],
      current: "play",
      want: ["Play: c", "Work: a d", "Home: b"],
    },
    {
      name: "the current space with no tabs here is left out",
      tabs: [tab("a", "work"), tab("b", "home")],
      current: "play",
      want: ["Work: a", "Home: b"],
    },
    {
      name: "no current space keeps library order",
      tabs: [tab("a", "home"), tab("b", "work")],
      current: null,
      want: ["Work: b", "Home: a"],
    },
    {
      name: "an unknown or missing space goes last, as other",
      tabs: [tab("a", "gone"), tab("b", "work"), tab("c", null), tab("d", "play")],
      current: "work",
      want: ["Work: b", "Play: d", "other: a c"],
    },
    {
      name: "an old build that names no shared space shows every tab in one group",
      tabs: [tab("a", null), tab("b", "elsewhere")],
      current: "work",
      want: ["all: a b"],
    },
    { name: "no tabs, no groups", tabs: [], current: "work", want: [] },
  ];
  test.each(cases)("$name", ({ tabs, current, want }) => {
    expect(groupBySpace(tabs, current, spaces).map(short)).toEqual(want);
  });

  test("with no spaces at all, every tab is in the one group", () => {
    expect(groupBySpace([tab("a", "work")], "work", []).map(short)).toEqual(["all: a"]);
  });

  test("a space listed twice is grouped once", () => {
    const twice = [...spaces, { id: "work", name: "Work" }];
    expect(groupBySpace([tab("a", "work")], null, twice).map(short)).toEqual(["Work: a"]);
  });
});

test("a device is live for ten minutes after it last synced", () => {
  expect(isLive(1000, 1000)).toBe(true);
  expect(isLive(1000, 1000 + LIVE_FOR)).toBe(true);
  expect(isLive(1000, 1001 + LIVE_FOR)).toBe(false);
  expect(isLive(null, 1000)).toBe(false);
  expect(LIVE_FOR).toBe(600);
});

test.each([
  ["Mac", "laptop"],
  ["iPad", "tablet"],
  ["iPhone", "phone"],
  ["Something new", "phone"],
] as const)("a %s draws as a %s", (kind, shape) => {
  expect(deviceShape(kind)).toBe(shape);
});

test("hosts and times read short", () => {
  expect(hostOf("https://news.example/a?b")).toBe("news.example");
  expect(hostOf("not a url")).toBe("not a url");
  expect(seenAgo(100, 130)).toBe("just now");
  expect(seenAgo(0, 300)).toBe("5 min ago");
  expect(seenAgo(0, 7200)).toBe("2 h ago");
  expect(seenAgo(0, 86_400)).toBe("yesterday");
  expect(seenAgo(0, 3 * 86_400)).toBe("3 days ago");
});
