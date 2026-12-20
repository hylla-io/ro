import { afterEach, expect, test } from "vitest";
import { render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
import "../mobile.css";
import { MobileController } from "../controller.svelte";
import { copy } from "../copy";
import { createMockTransport, type MockOptions } from "../mock";
import MobileApp from "../MobileApp.svelte";

// Panes on iPad, in WebKit: "Open beside" and "Open below" in a tab's menu
// and an applet's, "Close pane" and "Close split", by keyboard and by name,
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

test("iPad sidebar: a tab's menu opens it beside the tab in front, then Close split", async () => {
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
  await page.getByRole("menuitem", { name: copy.closeSplit }).click();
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
  expect(items()).toEqual(expect.arrayContaining([copy.closePane, copy.closeSplit]));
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
