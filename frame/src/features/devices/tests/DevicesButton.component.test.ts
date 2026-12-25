import { gave } from "$shared/lib/tests/names";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
import "$styles/global.css";
import type { SyncDevicesView, SyncDeviceTab } from "$shared/ipc/bindings";
import { devices } from "$domain/devices";
import DevicesButton from "../components/DevicesButton.svelte";
import { pressShiftTab, pressTab } from "$shared/testing/keyboard";

const native = vi.hoisted(() => ({
  devices: vi.fn(),
  open: vi.fn(async (_url: string, _newTab: boolean) => ({ outcome: "accepted" })),
  space: { active: "work" as string | null, all: ["work", "play"] },
  profile: "p1",
}));

vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings({ syncDevices: native.devices, browserOpenUrl: native.open as never });
});

vi.mock("$domain/tabs", () => ({
  tabs: {
    profile: () => ({ id: native.profile, kind: "default" }),
    spaces: () => native.space.all.map((id) => ({ id, name: id[0]!.toUpperCase() + id.slice(1) })),
    activeSpaceId: () => native.space.active,
  },
}));

const LABEL = "Tabs open on your other devices";

const tab = (n: number, space: string | null = "work", active = false): SyncDeviceTab => ({
  url: `https://site${n}.example/page`,
  title: `Page ${n}`,
  space,
  active,
});

function view(
  tabs: SyncDeviceTab[],
  name = "iPhone",
  { kind = "iPhone", ago = 120 }: { kind?: string; ago?: number | null } = {},
): SyncDevicesView {
  return {
    careful: false,
    profile: "p1",
    undo: null,
    devices: [
      {
        id: `dev-${name}`,
        name: gave(name),
        kind,
        last_seen: ago === null ? null : Math.floor(Date.now() / 1000) - ago,
        tabs,
      },
    ],
  };
}

/** Several devices in one view. */
function many(...views: SyncDevicesView[]): SyncDevicesView {
  return { ...views[0]!, devices: views.flatMap((one) => one.devices) };
}

const glyph = () => page.getByRole("button", { name: LABEL });
const panel = () => page.getByRole("dialog", { name: "Devices" });

/** Draws the button and opens its panel. */
async function opened() {
  render(DevicesButton);
  await glyph().click();
  await expect.element(panel()).toBeVisible();
}

beforeEach(() => {
  native.profile = "p1";
  native.space.active = "work";
  native.devices.mockReset();
  native.open.mockClear();
});

afterEach(() => {
  document.body.innerHTML = "";
  delete document.documentElement.dataset.reduceMotion;
});

/** The longest of a computed transition-duration list, in seconds. */
const longest = (durations: string) =>
  Math.max(
    ...durations
      .split(",")
      .map((one) => Number.parseFloat(one) * (/ms$/u.test(one.trim()) ? 1e-3 : 1)),
  );

/** Draws the button where the browser sets it: beside the plus, in the column. */
function inColumn() {
  const sidebar = document.createElement("div");
  sidebar.className = "browser-sidebar";
  sidebar.dataset.pointerIn = "false";
  const slot = document.createElement("div");
  slot.className = "new-tab-slot";
  sidebar.append(slot);
  document.body.append(sidebar);
  render(DevicesButton, { target: slot });
  return sidebar;
}

const opacity = () => getComputedStyle(glyph().element()).opacity;

test("nothing is drawn while no device is linked", async () => {
  native.devices.mockResolvedValue({ devices: [], careful: false, profile: null, undo: null });
  render(DevicesButton);
  await vi.waitFor(() => expect(native.devices).toHaveBeenCalled());
  await new Promise((settle) => setTimeout(settle, 50));
  expect(glyph().elements()).toHaveLength(0);
  // By class too, so a button drawn under another name would still fail here.
  expect(document.querySelector(".devices-button")).toBeNull();
});

test("a window of a profile the devices do not share shows no button", async () => {
  native.profile = "p2";
  native.devices.mockResolvedValue(view([tab(1)]));
  render(DevicesButton);
  await vi.waitFor(() => expect(native.devices).toHaveBeenCalled());
  await new Promise((settle) => setTimeout(settle, 50));
  expect(glyph().elements()).toHaveLength(0);
  expect(page.getByRole("list").elements()).toHaveLength(0);
});

test("one glyph, named for the panel it opens, and closed until asked", async () => {
  native.devices.mockResolvedValue(view([tab(1)]));
  render(DevicesButton);
  await expect.element(glyph()).toHaveAttribute("aria-expanded", "false");
  await expect.element(glyph()).toHaveAttribute("aria-haspopup", "dialog");
  expect(page.getByRole("dialog").elements()).toHaveLength(0);
  expect(page.getByRole("list").elements()).toHaveLength(0);
  const box = glyph().element().getBoundingClientRect();
  expect(box.width).toBeGreaterThanOrEqual(24);
  expect(box.height).toBeGreaterThanOrEqual(24);
});

test("a click opens the panel with the devices and their tabs", async () => {
  native.devices.mockResolvedValue(view([tab(1)]));
  await opened();
  await expect.element(glyph()).toHaveAttribute("aria-expanded", "true");
  expect(glyph().element().getAttribute("aria-controls")).toBe(panel().element().id);
  await expect
    .element(panel().getByRole("list", { name: "Tabs open on iPhone in Work" }))
    .toBeVisible();
  await expect
    .element(panel().getByRole("button", { name: "Open Page 1 from iPhone" }))
    .toBeVisible();
});

/** The titles of a list's rows, in order. */
const titlesIn = (list: ReturnType<typeof panel>) =>
  list
    .getByRole("button")
    .elements()
    .map((row) => row.querySelector(".tab-title")?.textContent);

test("each space shows its first five tabs, then all of them on request", async () => {
  native.devices.mockResolvedValue(
    view([
      ...[1, 2, 3, 4, 5, 6, 7].map((n) => tab(n, "work")),
      ...[8, 9, 10, 11, 12, 13].map((n) => tab(n, "play")),
    ]),
  );
  await opened();
  const head = panel()
    .getByRole("button", { name: /iPhone/u })
    .first();
  await expect.element(head).toHaveAttribute("aria-expanded", "true");
  const work = panel().getByRole("list", { name: "Tabs open on iPhone in Work" });
  const play = panel().getByRole("list", { name: "Tabs open on iPhone in Play" });
  await expect.element(work).toBeVisible();
  expect(work.getByRole("listitem").elements()).toHaveLength(5);
  expect(play.getByRole("listitem").elements()).toHaveLength(5);
  const showWork = panel().getByRole("button", { name: "Show all 7 in Work", exact: true });
  await expect.element(showWork).toHaveAttribute("aria-expanded", "false");
  expect(showWork.element().getAttribute("aria-controls")).toBe(work.element().id);
  await showWork.click();
  expect(work.getByRole("listitem").elements()).toHaveLength(7);
  // Only that space opened up; the other still shows five.
  expect(play.getByRole("listitem").elements()).toHaveLength(5);
  const fewer = panel().getByRole("button", { name: "Show fewer in Work", exact: true });
  await expect.element(fewer).toHaveAttribute("aria-expanded", "true");
  await expect.element(fewer).toHaveTextContent("Show fewer");
  await expect
    .element(panel().getByRole("button", { name: "Show all 6 in Play", exact: true }))
    .toBeVisible();
});

test("every tab shows, grouped by space: this one first, the rest in order, then Other", async () => {
  native.space.active = "play";
  native.devices.mockResolvedValue(
    view([tab(1, "work"), tab(2, "play"), tab(3, "gone"), tab(4, null), tab(5, "work")]),
  );
  await opened();
  await expect
    .element(panel().getByRole("list", { name: "Tabs open on iPhone in Play" }))
    .toBeVisible();
  const headings = panel()
    .getByRole("heading", { level: 4 })
    .elements()
    .map((h) => h.textContent?.trim());
  expect(headings).toEqual(["Play", "Work", "Other"]);
  const lists = panel()
    .getByRole("list")
    .elements()
    .map((list) => list.getAttribute("aria-label"));
  expect(lists).toEqual([
    "Tabs open on iPhone in Play",
    "Tabs open on iPhone in Work",
    "Other tabs open on iPhone",
  ]);
  expect(titlesIn(panel().getByRole("list", { name: "Tabs open on iPhone in Play" }))).toEqual([
    "Page 2",
  ]);
  expect(titlesIn(panel().getByRole("list", { name: "Tabs open on iPhone in Work" }))).toEqual([
    "Page 1",
    "Page 5",
  ]);
  expect(titlesIn(panel().getByRole("list", { name: "Other tabs open on iPhone" }))).toEqual([
    "Page 3",
    "Page 4",
  ]);
});

test("a device that keeps no spaces shows every tab in one list with no heading", async () => {
  native.space.active = "play";
  native.devices.mockResolvedValue(view([tab(1, null), tab(2, null)]));
  await opened();
  const list = panel().getByRole("list", { name: "Tabs open on iPhone", exact: true });
  await expect.element(list).toBeVisible();
  expect(list.getByRole("listitem").elements()).toHaveLength(2);
  expect(panel().getByRole("heading", { level: 4 }).elements()).toHaveLength(0);
});

test("a device with no tabs says so", async () => {
  native.devices.mockResolvedValue(view([]));
  await opened();
  await expect.element(panel().getByText("No tabs open")).toBeVisible();
  expect(panel().getByRole("list").elements()).toHaveLength(0);
});

test("each device is a heading over its button, and its shape matches its kind", async () => {
  native.devices.mockResolvedValue(
    many(
      view([tab(1)], "Desk", { kind: "Mac" }),
      view([tab(2)], "Slate", { kind: "iPad" }),
      view([tab(3)], "Pocket", { kind: "iPhone" }),
    ),
  );
  await opened();
  const titles = panel().getByRole("heading", { level: 3 });
  await expect.element(titles.first()).toBeVisible();
  expect(titles.elements().map((h) => h.querySelector(".device-name")?.textContent)).toEqual([
    "Desk",
    "Slate",
    "Pocket",
  ]);
  // The button inside each heading is what the keyboard reaches.
  for (const heading of titles.elements())
    expect(heading.querySelector("button[aria-expanded]")).not.toBeNull();
  const glyphs = titles.elements().map((h) => h.querySelector(".glyph svg")?.innerHTML);
  // Three kinds, three different drawings.
  expect(new Set(glyphs).size).toBe(3);
});

test("a device not heard from for over ten minutes says when it last synced, and steps back", async () => {
  native.devices.mockResolvedValue(
    many(
      view([tab(1)], "Fresh", { ago: 9 * 60 }),
      view([tab(2)], "Quiet", { ago: 3 * 3600 }),
      view([tab(3)], "Never", { ago: null }),
    ),
  );
  await opened();
  const fresh = panel().getByRole("button", { name: /Fresh/u }).first();
  const quiet = panel().getByRole("button", { name: /Quiet/u }).first();
  const never = panel().getByRole("button", { name: /Never/u }).first();
  await expect.element(fresh).toMatchTextContent("iPhone, synced 9 min ago");
  await expect.element(quiet).toMatchTextContent("iPhone, last synced 3 h ago");
  await expect.element(never).toMatchTextContent("iPhone, not synced yet");
  const live = (button: typeof fresh) =>
    button.element().closest<HTMLElement>(".device")?.dataset.live;
  expect([live(fresh), live(quiet), live(never)]).toEqual(["true", "false", "false"]);
  // Dimmed to the muted text colour, the one secondary lines already use.
  const color = (button: typeof fresh) =>
    getComputedStyle(button.element().querySelector(".device-name")!).color;
  const meta = getComputedStyle(quiet.element().querySelector(".device-meta")!).color;
  expect(color(quiet)).toBe(meta);
  expect(color(fresh)).not.toBe(meta);
});

test("the keyboard walks a device, its spaces' tabs and their Show all in order", async () => {
  native.devices.mockResolvedValue(
    view([...[1, 2, 3, 4, 5, 6].map((n) => tab(n, "work")), tab(7, "play")]),
  );
  await opened();
  const head = panel()
    .getByRole("button", { name: /iPhone/u })
    .first();
  await expect.element(head).toBeVisible();
  // The popover places focus once it opens; start from the device after that.
  await expect.poll(() => panel().element().contains(document.activeElement)).toBe(true);
  (head.element() as HTMLElement).focus();
  await expect.element(head).toHaveFocus();
  const names: (string | null)[] = [];
  for (let step = 0; step < 7; step++) {
    await pressTab();
    names.push(document.activeElement?.getAttribute("aria-label") ?? null);
  }
  expect(names).toEqual([
    "Open Page 1 from iPhone",
    "Open Page 2 from iPhone",
    "Open Page 3 from iPhone",
    "Open Page 4 from iPhone",
    "Open Page 5 from iPhone",
    "Show all 6 in Work",
    "Open Page 7 from iPhone",
  ]);
  // Showing all keeps the focus on the control, now after the whole list.
  await pressShiftTab();
  await userEvent.keyboard("{Enter}");
  expect(document.activeElement?.getAttribute("aria-label")).toBe("Show fewer in Work");
  await pressShiftTab();
  expect(document.activeElement?.getAttribute("aria-label")).toBe("Open Page 6 from iPhone");
});

test("a click opens the tab here in a new tab and closes the panel", async () => {
  native.devices.mockResolvedValue(view([tab(1, "work", true)]));
  await opened();
  const row = panel().getByRole("button", { name: "Open Page 1 from iPhone" });
  await expect.element(row).toMatchTextContent(/In front/u);
  await row.click();
  expect(native.open).toHaveBeenCalledWith("https://site1.example/page", true);
  await expect.element(glyph()).toHaveAttribute("aria-expanded", "false");
  await expect.poll(() => page.getByRole("dialog").elements()).toHaveLength(0);
});

test("the keyboard opens the panel, folds a device and opens a tab", async () => {
  native.devices.mockResolvedValue(view([tab(1)]));
  render(DevicesButton);
  await expect.element(glyph()).toBeVisible();
  (glyph().element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  await expect.element(panel()).toBeVisible();
  const head = panel()
    .getByRole("button", { name: /iPhone/u })
    .first();
  await expect.poll(() => panel().element().contains(document.activeElement)).toBe(true);
  (head.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  await expect.element(head).toHaveAttribute("aria-expanded", "false");
  expect(panel().getByRole("list").elements()).toHaveLength(0);
  await userEvent.keyboard("{Enter}");
  await expect.element(head).toHaveAttribute("aria-expanded", "true");
  await pressTab();
  expect(document.activeElement?.getAttribute("aria-label")).toBe("Open Page 1 from iPhone");
  await userEvent.keyboard("{Enter}");
  expect(native.open).toHaveBeenCalledWith("https://site1.example/page", true);
});

test("Escape closes the panel and gives focus back to the glyph", async () => {
  native.devices.mockResolvedValue(view([tab(1)]));
  render(DevicesButton);
  await expect.element(glyph()).toBeVisible();
  (glyph().element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  await expect.element(panel()).toBeVisible();
  await expect.poll(() => panel().element().contains(document.activeElement)).toBe(true);
  await userEvent.keyboard("{Escape}");
  await expect.element(glyph()).toHaveAttribute("aria-expanded", "false");
  await expect.element(glyph()).toHaveFocus();
  expect(native.open).not.toHaveBeenCalled();
});

test("the list stays current while only the glyph is showing", async () => {
  native.devices.mockResolvedValueOnce(view([tab(1)]));
  native.devices.mockResolvedValue(view([tab(1), tab(2)], "iPad"));
  render(DevicesButton);
  await expect.element(glyph()).toBeVisible();
  expect(native.devices).toHaveBeenCalledTimes(1);
  window.dispatchEvent(new CustomEvent(devices.DEVICES_CHANGED, { detail: true }));
  await vi.waitFor(() => expect(native.devices).toHaveBeenCalledTimes(2));
  await glyph().click();
  await expect
    .element(panel().getByRole("list", { name: "Tabs open on iPad in Work" }))
    .toBeVisible();
});

test("the glyph hides like the pinned extensions until the pointer is in the column", async () => {
  native.devices.mockResolvedValue(view([tab(1)]));
  const sidebar = inColumn();
  await expect.element(glyph()).toBeInTheDocument();
  expect(opacity()).toBe("0");
  sidebar.dataset.pointerIn = "true";
  await expect.poll(opacity).toBe("1");
  sidebar.dataset.pointerIn = "false";
  await expect.poll(opacity).toBe("0");
});

test("the keyboard and an open panel keep the glyph shown with the pointer away", async () => {
  native.devices.mockResolvedValue(view([tab(1)]));
  inColumn();
  await expect.element(glyph()).toBeInTheDocument();
  expect(opacity()).toBe("0");
  (glyph().element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  await expect.element(panel()).toBeVisible();
  // Focus is in the panel now: only the open state holds the glyph up.
  await expect.poll(() => panel().element().contains(document.activeElement)).toBe(true);
  await expect.poll(opacity).toBe("1");
  await userEvent.keyboard("{Escape}");
  await expect.element(glyph()).toHaveFocus();
  await expect.poll(opacity).toBe("1");
});

test("motion stops when the system asks for less", async () => {
  native.devices.mockResolvedValue(view([tab(1)]));
  await opened();
  const head = panel()
    .getByRole("button", { name: /iPhone/u })
    .first();
  await expect.element(head).toBeVisible();
  const chevron = (head.element() as HTMLElement).querySelector(".chevron")!;
  const button = glyph().element();
  const osReduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  if (!osReduced) {
    // With motion on, the glyph and the chevron do move: the check below means something.
    expect(longest(getComputedStyle(button).transitionDuration)).toBeGreaterThan(0.05);
    expect(longest(getComputedStyle(chevron).transitionDuration)).toBeGreaterThan(0.05);
  }
  // The in-app setting asks the same as the system does.
  document.documentElement.dataset.reduceMotion = "true";
  expect(longest(getComputedStyle(button).transitionDuration)).toBeLessThan(0.001);
  expect(longest(getComputedStyle(chevron).transitionDuration)).toBeLessThan(0.001);
});

// The panel and its popover machinery load on demand, out of the window's
// first load; the glyph is a plain button until they are here.
const realPanel = () => import("../components/DevicesPanel.svelte");
type PanelModule = Awaited<ReturnType<typeof realPanel>>;

/** A panel load held until the test lets it through. */
function heldPanel() {
  let release!: () => void;
  const gate = new Promise<void>((resolve) => (release = resolve));
  const loadPanel = vi.fn(async (): Promise<PanelModule> => {
    await gate;
    return realPanel();
  });
  return { loadPanel, release };
}

test("the first press opens the panel once it has loaded, with no second press", async () => {
  native.devices.mockResolvedValue(view([tab(1)]));
  const { loadPanel, release } = heldPanel();
  render(DevicesButton, { loadPanel });
  await expect.element(glyph()).toBeVisible();
  await glyph().click();
  expect(loadPanel).toHaveBeenCalledOnce();
  // Still loading: the glyph says it is closed and draws no panel yet.
  await expect.element(glyph()).toHaveAttribute("aria-expanded", "false");
  expect(page.getByRole("dialog").elements()).toHaveLength(0);
  release();
  await expect.element(panel()).toBeVisible();
  await expect.element(glyph()).toHaveAttribute("aria-expanded", "true");
  expect(glyph().element().getAttribute("aria-controls")).toBe(panel().element().id);
  expect(loadPanel).toHaveBeenCalledOnce();
});

test("Enter on the glyph before the panel has loaded opens it, and Escape gives focus back", async () => {
  native.devices.mockResolvedValue(view([tab(1)]));
  const { loadPanel, release } = heldPanel();
  render(DevicesButton, { loadPanel });
  await expect.element(glyph()).toBeVisible();
  (glyph().element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  release();
  await expect.element(panel()).toBeVisible();
  await expect.poll(() => panel().element().contains(document.activeElement)).toBe(true);
  await userEvent.keyboard("{Escape}");
  await expect.element(glyph()).toHaveAttribute("aria-expanded", "false");
  await expect.element(glyph()).toHaveFocus();
  expect(loadPanel).toHaveBeenCalledOnce();
});

test("focus warms the panel and stays on the glyph as the popover takes it over", async () => {
  native.devices.mockResolvedValue(view([tab(1)]));
  const loadPanel = vi.fn(realPanel);
  render(DevicesButton, { loadPanel });
  await expect.element(glyph()).toBeVisible();
  const before = glyph().element();
  expect(before.hasAttribute("data-popover-trigger")).toBe(false);
  (before as HTMLElement).focus();
  expect(loadPanel).toHaveBeenCalledOnce();
  // The popover's own trigger replaces the plain glyph, and holds the focus.
  await expect.poll(() => glyph().element().hasAttribute("data-popover-trigger")).toBe(true);
  expect(glyph().element()).not.toBe(before);
  await expect.element(glyph()).toHaveFocus();
  // Nothing opened on its own: focus only loads.
  await expect.element(glyph()).toHaveAttribute("aria-expanded", "false");
  expect(page.getByRole("dialog").elements()).toHaveLength(0);
  await userEvent.keyboard("{Enter}");
  await expect.element(panel()).toBeVisible();
  expect(loadPanel).toHaveBeenCalledOnce();
});

test("the pointer reaching the glyph warms the panel before it is pressed", async () => {
  native.devices.mockResolvedValue(view([tab(1)]));
  const loadPanel = vi.fn(realPanel);
  render(DevicesButton, { loadPanel });
  await expect.element(glyph()).toBeVisible();
  await userEvent.hover(glyph());
  expect(loadPanel).toHaveBeenCalledOnce();
  await expect.poll(() => glyph().element().hasAttribute("data-popover-trigger")).toBe(true);
  expect(page.getByRole("dialog").elements()).toHaveLength(0);
  await glyph().click();
  await expect.element(panel()).toBeVisible();
  expect(loadPanel).toHaveBeenCalledOnce();
});

test("a panel that fails to load leaves the glyph usable and loads again on the next press", async () => {
  native.devices.mockResolvedValue(view([tab(1)]));
  const loadPanel = vi
    .fn<() => Promise<PanelModule>>()
    .mockRejectedValueOnce(new Error("chunk gone"))
    .mockImplementation(realPanel);
  render(DevicesButton, { loadPanel });
  await expect.element(glyph()).toBeVisible();
  (glyph().element() as HTMLElement).focus();
  await vi.waitFor(() => expect(loadPanel).toHaveBeenCalledOnce());
  await new Promise((settle) => setTimeout(settle, 50));
  await expect.element(glyph()).toHaveAttribute("aria-expanded", "false");
  await expect.element(glyph()).toHaveFocus();
  expect(page.getByRole("dialog").elements()).toHaveLength(0);
  await userEvent.keyboard("{Enter}");
  await expect.element(panel()).toBeVisible();
  expect(loadPanel).toHaveBeenCalledTimes(2);
});
