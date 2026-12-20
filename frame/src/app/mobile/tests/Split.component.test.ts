import { afterEach, expect, test } from "vitest";
import { render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
import "../mobile.css";
import { MobileController } from "../controller.svelte";
import { copy } from "../copy";
import { createMockTransport, type MockOptions } from "../mock";
import MobileApp from "../MobileApp.svelte";

// Panes on iPad, in WebKit: "Open beside" and "Open below" in a tab's menu
// and an applet's, "Close pane" and "Exit split view", by keyboard and by name,
// and a start page in a pane that is not focused drawn in its own pane. An
// iPhone offers none of it. Native draws page views, dividers and the ring.

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

async function chrome(device: "iPad" | "iPhone", paneRects?: MockOptions["paneRects"]) {
  const wide = device === "iPad";
  await page.viewport(wide ? 1180 : 390, wide ? 820 : 844);
  const transport = createMockTransport({ paired: true, device, paneRects });
  const app = new MobileController(transport);
  await app.start();
  dispose = () => app.dispose();
  await app.setNavigation(true);
  const { container } = await render(MobileApp, { app, transport });
  // The app fills the window, as its own page gives it all the height.
  container.style.height = `${wide ? 820 : 844}px`;
  return { app, transport };
}

const items = () =>
  [...document.querySelectorAll<HTMLElement>("[role='menuitem']")].map((item) =>
    item.textContent?.trim(),
  );

test("iPad sidebar: a tab's menu opens it beside the tab in front, then Exit split view", async () => {
  const { app } = await chrome("iPad");
  const rows = () => [...document.querySelectorAll<HTMLElement>(".sidebar button.open")];
  const [first, second] = app.openTabs;
  // The tab in front has nothing to go beside.
  rows()[0]!.focus();
  await userEvent.keyboard("{Shift>}{F10}{/Shift}");
  await expect.element(page.getByRole("menu")).toBeVisible();
  expect(items()).not.toContain(copy.openBeside);
  await userEvent.keyboard("{Escape}");
  rows()[1]!.focus();
  await userEvent.keyboard("{Shift>}{F10}{/Shift}");
  const beside = page.getByRole("menuitem", { name: copy.openBeside });
  await expect.element(beside).toBeVisible();
  // Its layout size: the menu's opening scale shrinks what the screen shows.
  expect((beside.element() as HTMLElement).offsetHeight).toBeGreaterThanOrEqual(44);
  await beside.click();
  await expect.poll(() => app.split?.panes).toEqual([first!.id, second!.id]);
  expect(app.split?.shown).toBe(true);
  expect(app.activeTab?.id).toBe(second!.id);
  // Either pane's menu closes the split.
  rows()[0]!.focus();
  await userEvent.keyboard("{Shift>}{F10}{/Shift}");
  await page.getByRole("menuitem", { name: copy.exitSplit }).click();
  await expect.poll(() => app.split).toBeNull();
});

test("iPad switcher: an applet's menu opens it beside the page in front, as a pane", async () => {
  const { app } = await chrome("iPad");
  const group = page
    .getByRole("complementary", { name: copy.sidebar })
    .getByRole("navigation", { name: copy.applets });
  const lara = group.getByRole("button", { name: copy.appletOpen("lara"), exact: true });
  await expect.element(lara).toHaveAttribute("aria-haspopup", "menu");
  (lara.element() as HTMLElement).focus();
  await userEvent.keyboard("{Shift>}{F10}{/Shift}");
  await expect.element(page.getByRole("menu", { name: copy.appletActions("lara") })).toBeVisible();
  expect(items()).toEqual([
    copy.appletOpen("lara"),
    copy.openAppletBeside("lara"),
    copy.openAppletBelow("lara"),
    copy.editAppletIcon("lara"),
  ]);
  await page.getByRole("menuitem", { name: copy.openAppletBeside("lara") }).click();
  await expect.poll(() => app.split?.shown).toBe(true);
  // A pane, not the whole screen: the bars stay, no Back button.
  expect(app.frontApplet).toBeNull();
  expect(document.querySelector(".mobile")?.getAttribute("data-bars")).toBe("true");
});

test("iPad sidebar: Open below makes a third pane, Close pane takes one out and keeps its tab", async () => {
  const { app } = await chrome("iPad");
  const rows = () => [...document.querySelectorAll<HTMLElement>(".sidebar button.open")];
  const [first, second, third] = app.openTabs;
  await app.openBeside(second!.id);
  rows()[2]!.focus();
  await userEvent.keyboard("{Shift>}{F10}{/Shift}");
  expect(items()).toContain(copy.openBeside);
  await page.getByRole("menuitem", { name: copy.openBelow }).click();
  await expect.poll(() => app.split?.panes).toEqual([first!.id, second!.id, third!.id]);
  // The panes' own menus close one pane, or all.
  rows()[0]!.focus();
  await userEvent.keyboard("{Shift>}{F10}{/Shift}");
  expect(items()).toEqual(expect.arrayContaining([copy.closePane, copy.exitSplit]));
  await page.getByRole("menuitem", { name: copy.closePane }).click();
  await expect.poll(() => app.split?.panes).toEqual([second!.id, third!.id]);
  expect(app.openTabs.some((tab) => tab.id === first!.id)).toBe(true);
});

test("iPad: a new tab in a pane that is not focused draws in its own pane, and its button focuses it", async () => {
  const { app, transport } = await chrome("iPad");
  const [first] = app.openTabs;
  // A blank tab beside the page in front, then the page focused again.
  const blank = await transport.invoke("tab_open", { url: null, private: false });
  await app.activate(first!.id);
  await app.openBeside(blank);
  await app.activate(first!.id);
  transport.emit();
  const region = page.getByRole("region", { name: copy.paneLabel(copy.newTabPane) });
  await expect.element(region).toBeVisible();
  // Inside its own pane's rect, not across the page area.
  const box = (region.element() as HTMLElement).getBoundingClientRect();
  const slot = document.querySelector(".mobile .page")!.getBoundingClientRect();
  expect(box.width).toBeLessThan(slot.width * 0.6);
  expect(box.left).toBeGreaterThan(slot.left + slot.width * 0.4);
  // One named control, 44 points at least, and the page's own start page is
  // not drawn under the panes.
  const focus = region.getByRole("button", { name: copy.focusPaneNamed(copy.newTabPane) });
  const size = (focus.element() as HTMLElement).getBoundingClientRect();
  expect(size.height).toBeGreaterThanOrEqual(44);
  expect(size.width).toBeGreaterThanOrEqual(44);
  expect(document.querySelectorAll(".start").length).toBe(0);
  // Tab passing through it leaves the focused pane where it is; Return on
  // it makes it the focused pane, and its start page then takes the
  // keyboard.
  (focus.element() as HTMLElement).focus();
  await new Promise((resolve) => setTimeout(resolve, 50));
  expect(app.activeTab?.id).toBe(first!.id);
  await userEvent.keyboard("{Enter}");
  await expect.poll(() => app.activeTab?.id).toBe(blank);
  await expect.poll(() => document.querySelectorAll(".pane .start").length).toBe(1);
  await expect
    .poll(() => (document.activeElement as HTMLElement | null)?.closest(".pane") !== null)
    .toBe(true);
});

test("iPad: a pane's start page shows only where the sidebar leaves the pane free", async () => {
  // Native lays the panes over the whole window in the whole-screen layout;
  // here the first pane starts under the sidebar.
  const { app, transport } = await chrome("iPad", (page, panes) =>
    panes.map((id, at) => ({
      id,
      x: at === 0 ? 0 : page.left + page.width / 2,
      y: page.top,
      width: at === 0 ? page.left + page.width / 2 : page.width / 2,
      height: page.height,
    })),
  );
  const [first] = app.openTabs;
  const blank = await transport.invoke("tab_open", { url: null, private: false });
  await app.openBeside(first!.id);
  transport.emit();
  const region = page.getByRole("region", { name: copy.paneLabel(copy.newTabPane) });
  await expect.element(region).toBeVisible();
  expect(app.activeTab?.id).toBe(first!.id);
  expect(app.split?.panes).toEqual([blank, first!.id]);
  const box = (region.element() as HTMLElement).getBoundingClientRect();
  const slot = document.querySelector(".mobile .page")!.getBoundingClientRect();
  expect(Math.abs(box.left - slot.left)).toBeLessThan(1);
  expect(Math.abs(box.right - (slot.left + slot.width / 2))).toBeLessThan(1);
});

test("an iPhone offers no Open beside", async () => {
  const { app } = await chrome("iPhone");
  app.open("tabs");
  await expect.element(page.getByRole("dialog")).toBeVisible();
  const cards = [...document.querySelectorAll<HTMLElement>(".grid button.open")];
  cards[1]!.focus();
  await userEvent.keyboard("{Shift>}{F10}{/Shift}");
  await expect.element(page.getByRole("menu")).toBeVisible();
  expect(items()).not.toContain(copy.openBeside);
  expect(items()).not.toContain(copy.openBelow);
  await userEvent.keyboard("{Escape}");
  // An applet's menu on an iPhone: open it or change its icon, never beside.
  const lara = page
    .getByRole("dialog")
    .getByRole("navigation", { name: copy.applets })
    .getByRole("button", { name: copy.appletOpen("lara"), exact: true });
  (lara.element() as HTMLElement).focus();
  await userEvent.keyboard("{Shift>}{F10}{/Shift}");
  await expect.element(page.getByRole("menu")).toBeVisible();
  expect(items()).toEqual([copy.appletOpen("lara"), copy.editAppletIcon("lara")]);
});

test("iPad: a split shows a named Exit split view in the bar, sidebar shown or hidden", async () => {
  const { app } = await chrome("iPad");
  const [first, second] = app.openTabs;
  const exit = () => page.getByRole("button", { name: copy.exitSplit, exact: true });
  expect(exit().elements()).toHaveLength(0);
  await app.openBeside(second!.id);
  await expect.poll(() => app.split?.shown).toBe(true);
  // The sidebar's controls hold it, in reach and at 44 points.
  const sidebar = page.getByRole("complementary", { name: copy.sidebar });
  const inSidebar = sidebar.getByRole("button", { name: copy.exitSplit, exact: true });
  await expect.element(inSidebar).toBeVisible();
  const box = (inSidebar.element() as HTMLElement).getBoundingClientRect();
  expect(box.width).toBeGreaterThanOrEqual(44);
  expect(box.height).toBeGreaterThanOrEqual(44);
  // By keyboard: the split ends, and the focus lands on the address, not
  // on the page body.
  (inSidebar.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  await expect.poll(() => app.split).toBeNull();
  await expect.poll(() => exit().elements().length).toBe(0);
  await expect
    .poll(() => (document.activeElement as HTMLElement | null)?.classList.contains("address"))
    .toBe(true);
  expect(sidebar.element().contains(document.activeElement)).toBe(true);
  // With the sidebar hidden, the bar across the top holds it.
  await app.openBeside(first!.id);
  await expect.poll(() => app.split?.shown).toBe(true);
  app.sidebar = false;
  const bar = page.getByRole("navigation", { name: copy.appName });
  const inBar = bar.getByRole("button", { name: copy.exitSplit, exact: true });
  await expect.element(inBar).toBeVisible();
  (inBar.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  await expect.poll(() => app.split).toBeNull();
  await expect.poll(() => exit().elements().length).toBe(0);
  await expect
    .poll(() => (document.activeElement as HTMLElement | null)?.classList.contains("address"))
    .toBe(true);
  expect(bar.element().contains(document.activeElement)).toBe(true);
  expect(app.openTabs.some((tab) => tab.id === first!.id)).toBe(true);
  expect(app.openTabs.some((tab) => tab.id === second!.id)).toBe(true);
});

test("iPad: a window too small for the wide layout but wide enough for panes still shows the exit", async () => {
  const { app } = await chrome("iPad");
  const [, second] = app.openTabs;
  // 720 points: panes fit (700 and up), the wide layout does not (768 and up).
  await page.viewport(720, 820);
  await expect
    .poll(() => document.querySelector(".mobile")?.getAttribute("data-layout"))
    .toBe("phone");
  await app.openBeside(second!.id);
  await expect.poll(() => app.split?.shown).toBe(true);
  const bar = page.getByRole("navigation", { name: copy.appName });
  const exit = bar.getByRole("button", { name: copy.exitSplit, exact: true });
  await expect.element(exit).toBeVisible();
  const box = (exit.element() as HTMLElement).getBoundingClientRect();
  expect(box.width).toBeGreaterThanOrEqual(44);
  expect(box.height).toBeGreaterThanOrEqual(44);
  (exit.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  await expect.poll(() => app.split).toBeNull();
  await expect
    .poll(() => bar.getByRole("button", { name: copy.exitSplit }).elements().length)
    .toBe(0);
  await expect
    .poll(() => (document.activeElement as HTMLElement | null)?.classList.contains("address"))
    .toBe(true);
  expect(bar.element().contains(document.activeElement)).toBe(true);
});
