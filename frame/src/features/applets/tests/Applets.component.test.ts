import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { cleanup, render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
import type {
  AppletDone,
  AppletEdge,
  AppletLook,
  AppletPaneView,
  AppletPlace,
  AppletRect,
  AppletStageView,
  AppletSummary,
} from "$shared/ipc/bindings";
import { uiCommands } from "$domain/ui-commands";
import { emitNativeEvent } from "$shared/testing/native-events";
import AppletBand from "../components/AppletBand.svelte";
import AppletsRow from "../components/AppletsRow.svelte";
import AppletsSection from "../components/AppletsSection.svelte";
import * as stage from "../lib/stage.svelte";
import { pressTab } from "$shared/testing/keyboard";

const native = vi.hoisted(() => ({
  list: vi.fn(async (): Promise<AppletSummary[]> => []),
  open: vi.fn(
    async (
      _name: string,
      _rect: AppletRect,
      _fromPage: boolean,
      _beside: AppletEdge | null,
      _restoring?: boolean | null,
    ): Promise<AppletDone> => ({
      kind: "done",
    }),
  ),
  leave: vi.fn(async (_name: string | null) => true),
  setRect: vi.fn(async (_rect: AppletRect, _name: string | null): Promise<AppletPlace> => ({
    kind: "whole",
  })),
  icon: vi.fn(async (_name: string): Promise<string | null> => null),
  setLook: vi.fn(async (_name: string, _look: AppletLook | null): Promise<AppletDone> => ({
    kind: "done",
  })),
}));

vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings({
    appletsList: native.list,
    appletOpen: native.open,
    appletLeave: native.leave,
    appletSetRect: native.setRect,
    appletIcon: native.icon,
    appletSetLook: native.setLook,
  });
});

const applet = (name: string, overrides: Partial<AppletSummary> = {}): AppletSummary => ({
  name,
  server: `${name}.tail.ts.net`,
  last_sync_at: null,
  last_error: null,
  pending_entries: 0,
  pending_blobs: 0,
  syncing: false,
  ready: true,
  ...overrides,
});

beforeEach(async () => {
  stage.reset();
  vi.clearAllMocks();
  native.list.mockResolvedValue([applet("lara"), applet("notes")]);
  native.open.mockResolvedValue({ kind: "done" });
  await uiCommands.init();
});

afterEach(async () => {
  await cleanup();
  uiCommands.dispose();
  stage.reset();
});

async function mount() {
  render(AppletsRow);
  render(AppletBand);
  const lara = page.getByRole("button", { name: "Open lara" });
  await expect.element(lara).toBeVisible();
  return lara;
}

test("each applet is a named button in its own section under the spaces, reached by keyboard", async () => {
  const lara = await mount();
  await expect.element(page.getByRole("navigation", { name: "Applets" })).toBeVisible();
  await expect.element(page.getByRole("heading", { name: "Applets" })).toBeVisible();
  await expect.element(page.getByRole("button", { name: "Open notes", exact: true })).toBeVisible();
  (lara.element() as HTMLElement).focus();
  await pressTab();
  expect(document.activeElement?.getAttribute("aria-label")).toBe("Change the icon of lara");
  await pressTab();
  expect(document.activeElement?.getAttribute("aria-label")).toBe("Open notes");
});

test("opening takes the window under a band with the name and the way back", async () => {
  const lara = await mount();
  await lara.click();
  await expect.element(page.getByRole("heading", { name: "lara" })).toBeVisible();
  const back = page.getByRole("button", { name: "Back to browser" });
  await expect.element(back).toBeVisible();
  expect(native.open).toHaveBeenCalledTimes(1);
  const [name, rect, fromPage, beside] = native.open.mock.calls[0]!;
  expect(name).toBe("lara");
  expect(fromPage).toBe(false);
  expect(beside).toBeNull();
  expect(rect).toEqual({ x: 0, y: 44, width: window.innerWidth, height: window.innerHeight - 44 });
  await expect.element(lara).toHaveAttribute("aria-current", "page");
  const target = (back.element() as HTMLElement).getBoundingClientRect();
  expect(target.width).toBeGreaterThanOrEqual(44);
  expect(target.height).toBeGreaterThanOrEqual(44);
  expect(back.element().getAttribute("aria-keyshortcuts")).toBe("Meta+Alt+B");

  await back.click();
  expect(native.leave).toHaveBeenCalledTimes(1);
  expect(native.leave.mock.calls[0]![0]).toBeNull();
  await expect.element(page.getByRole("heading", { name: "lara" })).not.toBeInTheDocument();
  await vi.waitFor(() => expect(document.activeElement).toBe(lara.element()));
});

test("leaving by the menu takes the band away and gives the keyboard back", async () => {
  const lara = await mount();
  (lara.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  await expect.element(page.getByRole("heading", { name: "lara" })).toBeVisible();
  emitNativeEvent("uiCommand", stage.LEFT);
  await expect.element(page.getByRole("heading", { name: "lara" })).not.toBeInTheDocument();
  expect(native.leave).not.toHaveBeenCalled();
  await vi.waitFor(() => expect(document.activeElement).toBe(lara.element()));
});

test("an applet added or removed shows under the spaces at once", async () => {
  await mount();
  native.list.mockResolvedValue([applet("lara"), applet("notes"), applet("tutor")]);
  emitNativeEvent("uiCommand", stage.CHANGED);
  await expect.element(page.getByRole("button", { name: "Open tutor" })).toBeVisible();
  native.list.mockResolvedValue([applet("lara")]);
  emitNativeEvent("uiCommand", stage.CHANGED);
  await expect
    .element(page.getByRole("button", { name: "Open notes", exact: true }))
    .not.toBeInTheDocument();
});

test("a refused open says why beside the applets and keeps the pages", async () => {
  native.open.mockResolvedValueOnce({ kind: "refused", message: "the applet view was not made" });
  const lara = await mount();
  await lara.click();
  await expect
    .element(page.getByRole("status"))
    .toHaveTextContent("lara did not open: the applet view was not made");
  await expect
    .element(page.getByRole("button", { name: "Back to browser" }))
    .not.toBeInTheDocument();
  expect(lara.element().getAttribute("aria-current")).toBeNull();
});

test("an applet not yet on this Mac still opens, so native can fetch it", async () => {
  native.list.mockResolvedValue([applet("lara", { ready: false })]);
  const lara = await mount();
  await expect.element(lara).not.toHaveAttribute("aria-disabled");
  await expect
    .element(lara)
    .toHaveAttribute("title", "lara is not on this Mac yet; opening it fetches it");
  await lara.click();
  await vi.waitFor(() => expect(native.open).toHaveBeenCalledTimes(1));
  expect(native.open.mock.calls[0]?.[0]).toBe("lara");
});

test("the applet left open at the last launch opens again, once", async () => {
  native.list.mockResolvedValue([applet("lara", { resume: true }), applet("notes")]);
  await mount();
  await expect.element(page.getByRole("heading", { name: "lara" })).toBeVisible();
  expect(native.open).toHaveBeenCalledTimes(1);
  expect(native.open.mock.calls[0]![2]).toBe(false);
  await stage.refresh();
  expect(native.open).toHaveBeenCalledTimes(1);
});

test("with no applets nothing is drawn", async () => {
  native.list.mockResolvedValue([]);
  render(AppletsRow);
  render(AppletBand);
  await vi.waitFor(() => expect(native.list).toHaveBeenCalled());
  await expect.element(page.getByRole("navigation", { name: "Applets" })).not.toBeInTheDocument();
});

/** Where native lays one applet out beside the pages. */
const pane = (overrides: Partial<AppletPaneView> = {}): AppletPaneView => ({
  name: "lara",
  edge: "left",
  bar: { x: 8, y: 8, width: 400, height: 44 },
  view: { x: 8, y: 52, width: 400, height: 600 },
  divider: { x: 408, y: 8, width: 16, height: 644 },
  ratio: 0.4,
  share: 0.4,
  moves: ["left", "right", "bottom"],
  ...overrides,
});

/** Where native lays the applets out: lara at the left, 40 percent, by default. */
const placed = (overrides: Partial<AppletStageView> = {}): AppletStageView => ({
  panes: [pane()],
  pages: { x: 424, y: 8, width: 600, height: 644 },
  order: ["lara", null],
  offers: ["right", "left", "bottom"],
  ...overrides,
});

/** A click by keyboard: the fixed bars of a narrow test page can cover the sidebar. */
async function press(target: { element(): Element }) {
  (target.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
}

function moveNative(view: AppletStageView | null) {
  window.dispatchEvent(new CustomEvent(stage.SIDE_EVENT, { detail: view }));
}

async function besideLara() {
  const lara = await mount();
  await lara.click();
  await page.getByRole("button", { name: "Show lara beside the browser" }).click();
  await vi.waitFor(() => expect(native.open).toHaveBeenCalledTimes(2));
  moveNative(placed());
  return lara;
}

test("the band shows the applet beside the browser, and the chrome comes back", async () => {
  const lara = await mount();
  await lara.click();
  const beside = page.getByRole("button", { name: "Show lara beside the browser" });
  await expect.element(beside).toBeVisible();
  expect(stage.holdsWindow()).toBe(true);
  await beside.click();
  await vi.waitFor(() => expect(native.open).toHaveBeenCalledTimes(2));
  expect(native.open.mock.calls[1]![0]).toBe("lara");
  expect(native.open.mock.calls[1]![3]).toBe("left");
  await expect
    .element(page.getByRole("heading", { name: "lara", level: 1 }))
    .not.toBeInTheDocument();
  expect(stage.holdsWindow()).toBe(false);
  expect(stage.besidePages()).toBe(true);

  moveNative(placed());
  const bar = page.getByRole("region", { name: "lara, applet beside the page" });
  await expect.element(bar).toBeVisible();
  await expect.element(page.getByRole("heading", { name: "lara", level: 2 })).toBeVisible();
  for (const control of [
    "Show lara in the whole window",
    "Move lara to the right side",
    "Close lara",
  ]) {
    const button = page.getByRole("button", { name: control });
    await expect.element(button).toBeVisible();
    const target = (button.element() as HTMLElement).getBoundingClientRect();
    expect(target.width).toBeGreaterThanOrEqual(44);
    expect(target.height).toBeGreaterThanOrEqual(44);
  }
  // The chrome's page area keeps clear of the pane and the gap.
  const root = document.documentElement;
  expect(root.dataset["appletPanes"]).toBe("1");
  expect(root.style.getPropertyValue("--applet-room-left")).toBe("416px");
  expect(root.style.getPropertyValue("--applet-room-right")).toBe("0px");
});

test("the divider is a named separator with its value, moved by keyboard", async () => {
  await besideLara();
  const divider = page.getByRole("separator", { name: "Resize lara and page" });
  await expect.element(divider).toBeVisible();
  await expect.element(divider).toHaveAttribute("aria-valuenow", "40");
  await expect.element(divider).toHaveAttribute("aria-orientation", "vertical");
  await expect
    .element(divider)
    .toHaveAttribute("aria-valuetext", "lara 40 percent, page 60 percent");
  // The whole gap is the target: wider than the pages' own 8 points.
  expect((divider.element() as HTMLElement).getBoundingClientRect().width).toBe(16);

  native.setRect.mockResolvedValueOnce({
    kind: "beside",
    view: placed({ panes: [pane({ ratio: 0.45, share: 0.45 })] }),
  });
  (divider.element() as HTMLElement).focus();
  await userEvent.keyboard("{ArrowRight}");
  await vi.waitFor(() => expect(native.setRect).toHaveBeenCalledTimes(1));
  // The divider's new middle goes to native, named by its applet.
  expect(native.setRect.mock.calls[0]).toEqual([{ x: 428, y: 330, width: 0, height: 0 }, "lara"]);
  await expect.element(divider).toHaveAttribute("aria-valuenow", "45");

  await userEvent.keyboard("{Shift>}{ArrowLeft}{/Shift}");
  await vi.waitFor(() => expect(native.setRect).toHaveBeenCalledTimes(2));
  expect(native.setRect.mock.calls[1]![0]).toEqual({ x: 380, y: 330, width: 0, height: 0 });
});

test("the divider reads the share the pane shows, not the one kept", async () => {
  await besideLara();
  // A tight window holds a kept 20 percent to each part's least width.
  moveNative(placed({ panes: [pane({ ratio: 0.2, share: 0.45 })] }));
  const divider = page.getByRole("separator", { name: "Resize lara and page" });
  await expect.element(divider).toHaveAttribute("aria-valuenow", "45");
  await expect
    .element(divider)
    .toHaveAttribute("aria-valuetext", "lara 45 percent, page 55 percent");
});

test("a window too small for every pane keeps one bar and its way out, with no divider", async () => {
  await besideLara();
  moveNative(
    placed({
      panes: [
        pane({
          bar: { x: 8, y: 8, width: 416, height: 44 },
          view: { x: 8, y: 52, width: 416, height: 600 },
          divider: null,
          share: 1,
        }),
      ],
      pages: null,
      order: ["lara"],
      offers: [],
    }),
  );
  await expect
    .element(page.getByRole("region", { name: "lara, applet beside the page" }))
    .toBeVisible();
  await expect.element(page.getByRole("button", { name: "Close lara" })).toBeVisible();
  await expect
    .element(page.getByRole("separator", { name: "Resize lara and page" }))
    .not.toBeInTheDocument();
  expect(document.documentElement.style.getPropertyValue("--applet-room-left")).toBe("416px");
});

test("Move steps only through the edges native says every pane still fits at", async () => {
  await besideLara();
  // Right would hide the pages: Move skips it and goes to the bottom.
  moveNative(placed({ panes: [pane({ moves: ["bottom"] })] }));
  const move = page.getByRole("button", { name: "Move lara to the bottom" });
  await expect.element(move).toBeVisible();
  await expect
    .element(page.getByRole("button", { name: "Move lara to the right side" }))
    .not.toBeInTheDocument();
  await press(move);
  await vi.waitFor(() => expect(native.open).toHaveBeenCalledTimes(3));
  expect(native.open.mock.calls[2]![3]).toBe("bottom");
  // No edge fits: Move is not offered; the other controls stay.
  moveNative(placed({ panes: [pane({ moves: [] })] }));
  await expect
    .element(page.getByRole("button", { name: "Move lara to the bottom" }))
    .not.toBeInTheDocument();
  await expect.element(page.getByRole("button", { name: "Close lara" })).toBeVisible();
});

test("at the right edge the divider's value is the rest's share", async () => {
  await besideLara();
  moveNative(
    placed({
      panes: [
        pane({
          edge: "right",
          bar: { x: 608, y: 8, width: 400, height: 44 },
          view: { x: 608, y: 52, width: 400, height: 600 },
          divider: { x: 592, y: 8, width: 16, height: 644 },
        }),
      ],
      pages: { x: 8, y: 8, width: 584, height: 644 },
      order: [null, "lara"],
    }),
  );
  const divider = page.getByRole("separator", { name: "Resize lara and page" });
  await expect.element(divider).toHaveAttribute("aria-valuenow", "60");
  await expect.element(page.getByRole("button", { name: "Move lara to the bottom" })).toBeVisible();
  (divider.element() as HTMLElement).focus();
  await userEvent.keyboard("{ArrowLeft}");
  await vi.waitFor(() => expect(native.setRect).toHaveBeenCalledTimes(1));
  expect(native.setRect.mock.calls[0]![0]).toEqual({ x: 588, y: 330, width: 0, height: 0 });
});

test("a pane at the bottom has a divider across, moved up and down", async () => {
  await besideLara();
  moveNative(
    placed({
      panes: [
        pane({
          edge: "bottom",
          bar: { x: 8, y: 460, width: 1000, height: 44 },
          view: { x: 8, y: 504, width: 1000, height: 148 },
          divider: { x: 8, y: 444, width: 1000, height: 16 },
          share: 0.3,
        }),
      ],
      pages: { x: 8, y: 8, width: 1000, height: 436 },
      order: [null, "lara"],
    }),
  );
  const divider = page.getByRole("separator", { name: "Resize lara and page" });
  await expect.element(divider).toHaveAttribute("aria-orientation", "horizontal");
  await expect.element(divider).toHaveAttribute("aria-valuenow", "70");
  await expect
    .element(divider)
    .toHaveAttribute("aria-valuetext", "page 70 percent, lara 30 percent");
  await expect
    .element(page.getByRole("button", { name: "Move lara to the left side" }))
    .toBeVisible();
  expect(document.documentElement.style.getPropertyValue("--applet-room-bottom")).toBe("208px");
  (divider.element() as HTMLElement).focus();
  await userEvent.keyboard("{ArrowUp}");
  await vi.waitFor(() => expect(native.setRect).toHaveBeenCalledTimes(1));
  // Up moves the divider up: the applet grows.
  expect(native.setRect.mock.calls[0]![0]).toEqual({ x: 508, y: 440, width: 0, height: 0 });
});

test("another applet asks where to open: beside the page too, or the whole window", async () => {
  await besideLara();
  const notes = page.getByRole("button", { name: "Open notes", exact: true });
  await expect.element(notes).toHaveAttribute("aria-expanded", "false");
  await press(notes);
  const choice = page.getByRole("group", { name: "Where to open notes" });
  await expect.element(choice).toBeVisible();
  await expect.element(notes).toHaveAttribute("aria-expanded", "true");
  const besideNotes = page.getByRole("button", { name: "Open notes beside the page" });
  await vi.waitFor(() => expect(document.activeElement).toBe(besideNotes.element()));
  for (const control of [
    besideNotes,
    page.getByRole("button", { name: "Open notes in the whole window" }),
  ]) {
    const target = (control.element() as HTMLElement).getBoundingClientRect();
    expect(target.height).toBeGreaterThanOrEqual(44);
  }
  expect(native.open).toHaveBeenCalledTimes(2);
  await press(besideNotes);
  await vi.waitFor(() => expect(native.open).toHaveBeenCalledTimes(3));
  // The first edge native offers.
  expect(native.open.mock.calls[2]![0]).toBe("notes");
  expect(native.open.mock.calls[2]![3]).toBe("right");
  expect(stage.shownApplets()).toEqual(["lara", "notes"]);
  await expect.element(choice).not.toBeInTheDocument();

  // Two bars, each with its own divider, in the layout's order.
  moveNative(
    placed({
      panes: [
        pane(),
        pane({
          name: "notes",
          edge: "right",
          bar: { x: 708, y: 8, width: 300, height: 44 },
          view: { x: 708, y: 52, width: 300, height: 600 },
          divider: { x: 692, y: 8, width: 16, height: 644 },
          share: 0.3,
        }),
      ],
      pages: { x: 424, y: 8, width: 268, height: 644 },
      order: ["lara", null, "notes"],
    }),
  );
  await expect
    .element(page.getByRole("separator", { name: "Resize notes and page" }))
    .toBeVisible();
  const bars = [...document.querySelectorAll("[data-applet-bar]")].map((bar) =>
    bar.getAttribute("data-applet-bar"),
  );
  expect(bars).toEqual(["lara", "notes"]);
  // Tab goes from lara's bar to notes's in the layout's order.
  (page.getByRole("button", { name: "Close lara" }).element() as HTMLElement).focus();
  await pressTab();
  await pressTab();
  expect(document.activeElement?.getAttribute("aria-label")).toBe("Show notes in the whole window");

  // Closing one keeps the other and gives its bar the keyboard.
  await press(page.getByRole("button", { name: "Close notes" }));
  await vi.waitFor(() => expect(native.leave).toHaveBeenCalledWith("notes"));
  expect(stage.shownApplets()).toEqual(["lara"]);
  await vi.waitFor(() =>
    expect(document.activeElement?.getAttribute("aria-label")).toBe(
      "Show lara in the whole window",
    ),
  );
});

test("with no room for another pane only the whole window is offered", async () => {
  await besideLara();
  moveNative(placed({ offers: [] }));
  await press(page.getByRole("button", { name: "Open notes", exact: true }));
  await expect.element(page.getByRole("group", { name: "Where to open notes" })).toBeVisible();
  await expect.element(page.getByText("No room beside the page for another applet")).toBeVisible();
  await expect
    .element(page.getByRole("button", { name: "Open notes beside the page" }))
    .not.toBeInTheDocument();
  const whole = page.getByRole("button", { name: "Open notes in the whole window" });
  await vi.waitFor(() => expect(document.activeElement).toBe(whole.element()));
  // Escape puts the choice away and the keyboard back on the applet.
  await userEvent.keyboard("{Escape}");
  await expect
    .element(page.getByRole("group", { name: "Where to open notes" }))
    .not.toBeInTheDocument();
  expect(document.activeElement?.getAttribute("aria-label")).toBe("Open notes");
  expect(native.open).toHaveBeenCalledTimes(2);
});

test("three panes are the most: a fourth applet is offered only the whole window", async () => {
  native.list.mockResolvedValue([applet("a"), applet("b"), applet("c"), applet("d")]);
  render(AppletsRow);
  render(AppletBand);
  await expect.element(page.getByRole("button", { name: "Open a" })).toBeVisible();
  for (const [name, edge] of [
    ["a", "left"],
    ["b", "right"],
    ["c", "bottom"],
  ] as const) {
    expect(await stage.open(name, { beside: edge })).toBe(true);
  }
  moveNative(
    placed({
      panes: ["a", "b", "c"].map((name) => pane({ name })),
      order: ["a", null, "b", "c"],
    }),
  );
  expect(stage.offers()).toEqual([]);
  await press(page.getByRole("button", { name: "Open d", exact: true }));
  await expect
    .element(page.getByRole("button", { name: "Open d beside the page" }))
    .not.toBeInTheDocument();
  await press(page.getByRole("button", { name: "Open d in the whole window" }));
  await vi.waitFor(() => expect(native.open).toHaveBeenCalledTimes(4));
  expect(native.open.mock.calls[3]![3]).toBeNull();
  expect(stage.shownApplets()).toEqual(["d"]);
  expect(stage.holdsWindow()).toBe(true);
});

test("the whole window comes back from beside the pages, under the band", async () => {
  await besideLara();
  await page.getByRole("button", { name: "Show lara in the whole window" }).click();
  await vi.waitFor(() => expect(native.open).toHaveBeenCalledTimes(3));
  const [, rect, , beside] = native.open.mock.calls[2]!;
  expect(beside).toBeNull();
  expect(rect).toEqual({ x: 0, y: 44, width: window.innerWidth, height: window.innerHeight - 44 });
  await expect.element(page.getByRole("heading", { name: "lara", level: 1 })).toBeVisible();
  await expect.element(page.getByRole("separator")).not.toBeInTheDocument();
  expect(stage.holdsWindow()).toBe(true);
  expect(document.documentElement.dataset["appletPanes"]).toBeUndefined();
});

test("beside the pages, another tab keeps the applet; closing the last ends the stage", async () => {
  await besideLara();
  stage.frontChanged(null, "tab-1");
  stage.frontChanged(null, "tab-2");
  expect(native.leave).not.toHaveBeenCalled();
  await page.getByRole("button", { name: "Close lara" }).click();
  expect(native.leave).toHaveBeenCalledTimes(1);
  expect(native.leave.mock.calls[0]![0]).toBeNull();
  await expect.element(page.getByRole("separator")).not.toBeInTheDocument();
});

test("applets kept beside the pages open there again at launch, outermost first", async () => {
  native.list.mockResolvedValue([
    applet("notes", { resume: true, resume_at: 1, beside: "bottom" }),
    applet("lara", { resume: true, resume_at: 0, beside: "right" }),
    applet("clock"),
  ]);
  render(AppletBand);
  await vi.waitFor(() => expect(native.open).toHaveBeenCalledTimes(2));
  expect(native.open.mock.calls.map((call) => [call[0], call[3]])).toEqual([
    ["lara", "right"],
    ["notes", "bottom"],
  ]);
  expect(stage.holdsWindow()).toBe(false);
  expect(stage.shownApplets()).toEqual(["lara", "notes"]);
  // Each restore says so, so native leaves the kept stage as it was.
  expect(native.open.mock.calls.map((call) => call[4])).toEqual([true, true]);
});

test("an applet kept beside the pages that no longer fits is passed over, not the rest", async () => {
  native.list.mockResolvedValue([
    applet("lara", { resume: true, resume_at: 0, beside: "right" }),
    applet("notes", { resume: true, resume_at: 1, beside: "bottom" }),
    applet("clock", { resume: true, resume_at: 2, beside: "left" }),
  ]);
  native.open
    .mockResolvedValueOnce({ kind: "done" })
    .mockResolvedValueOnce({ kind: "refused", message: "there is no room beside the page" });
  render(AppletBand);
  await vi.waitFor(() => expect(native.open).toHaveBeenCalledTimes(3));
  expect(native.open.mock.calls.map((call) => call[0])).toEqual(["lara", "notes", "clock"]);
  await vi.waitFor(() => expect(stage.shownApplets()).toEqual(["lara", "clock"]));
});

/** A whole 1×1 PNG, so the image decodes. */
const PNG =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";

const markOf = (name: string) =>
  page
    .getByRole("button", { name: `Open ${name}`, exact: true })
    .element()
    .querySelector("[data-applet-mark], .space-glyph") as HTMLElement | null;

test("each applet wears the picked mark, else its own icon, else its first letter", async () => {
  native.list.mockResolvedValue([
    applet("lara", { look: { icon: { kind: "symbol", index: 2 }, color: 3 }, icon_key: "k1" }),
    applet("notes", { icon_key: "k2" }),
    applet("plain"),
  ]);
  native.icon.mockResolvedValue(PNG);
  await mount();
  await vi.waitFor(() => expect(markOf("notes")?.getAttribute("data-applet-mark")).toBe("own"));
  expect(markOf("notes")?.getAttribute("src")).toBe(PNG);
  expect(markOf("notes")?.getAttribute("alt")).toBe("");
  expect(markOf("lara")?.classList.contains("space-glyph")).toBe(true);
  expect(markOf("lara")?.getAttribute("data-space-hue")).toBe("3");
  expect(markOf("plain")?.getAttribute("data-applet-mark")).toBe("letter");
  expect(markOf("plain")?.textContent).toBe("P");
  // The icon bytes come by command, never from applet:// in the chrome.
  expect(native.icon.mock.calls.map(([name]) => name).sort()).toEqual(["lara", "notes"]);
  expect(document.querySelector('img[src^="applet:"]')).toBeNull();
});

test("an icon that passed every check but does not decode shows the first letter", async () => {
  native.list.mockResolvedValue([applet("lara"), applet("notes", { icon_key: "k2" })]);
  native.icon.mockResolvedValue("data:image/png;base64,AAAAAAAA");
  await mount();
  await vi.waitFor(() => expect(native.icon).toHaveBeenCalled());
  await vi.waitFor(() => expect(markOf("notes")?.getAttribute("data-applet-mark")).toBe("letter"));
  expect(markOf("notes")?.textContent).toBe("N");
});

test("Escape while a pick is still being kept reads the list again once it is put back", async () => {
  native.list.mockResolvedValue([applet("lara")]);
  await mount();
  let release = () => {};
  native.setLook.mockImplementationOnce(
    () => new Promise<AppletDone>((done) => (release = () => done({ kind: "done" }))),
  );
  await page.getByRole("button", { name: "Change the icon of lara" }).click();
  const picker = page.getByRole("group", { name: "Icon of lara" });
  await picker.getByRole("radio", { name: "Symbol 5" }).click();
  await userEvent.keyboard("{Escape}");
  await expect.element(picker).not.toBeInTheDocument();
  const reads = native.list.mock.calls.length;
  release();
  await vi.waitFor(() => expect(native.setLook).toHaveBeenLastCalledWith("lara", null));
  await vi.waitFor(() => expect(native.list.mock.calls.length).toBeGreaterThan(reads));
});

test("Escape in another layer is left to it", async () => {
  native.list.mockResolvedValue([applet("lara")]);
  await mount();
  await page.getByRole("button", { name: "Change the icon of lara" }).click();
  const picker = page.getByRole("group", { name: "Icon of lara" });
  await picker.getByRole("radio", { name: "Symbol 5" }).click();
  const field = document.createElement("input");
  field.setAttribute("aria-label", "Address");
  document.body.append(field);
  try {
    field.focus();
    await userEvent.keyboard("{Escape}");
    await expect.element(picker).toBeVisible();
    expect(native.setLook).toHaveBeenCalledTimes(1);
  } finally {
    field.remove();
  }
});

test("the space picker sets an applet's icon, kept at once, and its own icon comes back", async () => {
  native.list.mockResolvedValue([applet("lara"), applet("notes")]);
  await mount();
  const pencil = page.getByRole("button", { name: "Change the icon of lara" });
  (pencil.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  const picker = page.getByRole("group", { name: "Icon of lara" });
  await expect.element(picker).toBeVisible();
  await expect.element(pencil).toHaveAttribute("aria-expanded", "true");
  const own = picker.getByRole("radio", { name: "Use the applet's own icon" });
  await expect.element(own).toHaveAttribute("aria-checked", "true");
  await vi.waitFor(() => expect(document.activeElement).toBe(own.element()));

  native.list.mockResolvedValue([
    applet("lara", { look: { icon: { kind: "symbol", index: 4 }, color: 0 } }),
    applet("notes"),
  ]);
  await picker.getByRole("radio", { name: "Symbol 5" }).click();
  expect(native.setLook).toHaveBeenLastCalledWith("lara", {
    icon: { kind: "symbol", index: 4 },
    color: 0,
  });
  await vi.waitFor(() => expect(markOf("lara")?.classList.contains("space-glyph")).toBe(true));

  await own.click();
  expect(native.setLook).toHaveBeenLastCalledWith("lara", null);
  await page.getByRole("button", { name: "Done" }).click();
  await expect.element(picker).not.toBeInTheDocument();
  await vi.waitFor(() => expect(document.activeElement).toBe(pencil.element()));
});

test("a secondary click opens the picker; Escape puts the icon back as it was", async () => {
  native.list.mockResolvedValue([
    applet("lara", { look: { icon: { kind: "emoji", text: "🚀" }, color: 2 } }),
  ]);
  const lara = await mount();
  await lara.click({ button: "right" });
  const picker = page.getByRole("group", { name: "Icon of lara" });
  await expect.element(picker).toBeVisible();
  expect(native.open).not.toHaveBeenCalled();
  await picker.getByRole("radio", { name: "Color 6" }).click();
  expect(native.setLook).toHaveBeenLastCalledWith("lara", {
    icon: { kind: "emoji", text: "🚀" },
    color: 5,
  });
  await userEvent.keyboard("{Escape}");
  await expect.element(picker).not.toBeInTheDocument();
  await vi.waitFor(() =>
    expect(native.setLook).toHaveBeenLastCalledWith("lara", {
      icon: { kind: "emoji", text: "🚀" },
      color: 2,
    }),
  );
});

test("a pick native refused says why and stays open", async () => {
  native.setLook.mockResolvedValueOnce({ kind: "refused", message: "this applet is not added" });
  await mount();
  await page.getByRole("button", { name: "Change the icon of lara" }).click();
  await page.getByRole("radio", { name: "Symbol 1", exact: true }).click();
  await expect
    .element(page.getByRole("alert"))
    .toHaveTextContent("The icon was not kept: this applet is not added");
  await expect.element(page.getByRole("group", { name: "Icon of lara" })).toBeVisible();
});

test("the section loads only once there is an applet to show", async () => {
  native.list.mockResolvedValue([]);
  render(AppletsSection);
  await stage.refresh();
  await expect.element(page.getByRole("heading", { name: "Applets" })).not.toBeInTheDocument();
  native.list.mockResolvedValue([applet("lara")]);
  await stage.refresh();
  await expect.element(page.getByRole("heading", { name: "Applets" })).toBeVisible();
  await expect.element(page.getByRole("button", { name: "Open lara" })).toBeVisible();
});
