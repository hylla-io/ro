import { afterEach, expect, test } from "vitest";
import { render } from "vitest-browser-svelte";
import { page } from "vitest/browser";
import "../mobile.css";
import { pressShiftTab, pressTab } from "$shared/testing/keyboard";
import { MobileController } from "../controller.svelte";
import { copy } from "../copy";
import { createMockTransport } from "../mock";
import MobileApp from "../MobileApp.svelte";

// The page menu in a strict room: it says so, and turns strict off for this
// room in one step, by keyboard too, with nothing reloaded.

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

async function phone({ strict = true } = {}) {
  await page.viewport(390, 844);
  const transport = createMockTransport({ paired: true });
  const app = new MobileController(transport);
  await app.start();
  dispose = () => app.dispose();
  await render(MobileApp, { app, transport });
  await transport.invoke("tab_navigate", {
    id: app.state.activeId!,
    input: "https://news.example/",
  });
  await expect.poll(() => app.activeTab?.url).toBe("https://news.example/");
  const room = app.library.currentSpaceId!;
  if (strict)
    await transport.invoke("library", {
      command: { kind: "setSpaceProtection", id: room, option: "strict", choice: "on" },
    });
  return { app, transport, room };
}

const strictOf = (app: MobileController, room: string) =>
  app.library.spaces.find((space) => space.id === room)?.effective?.strict;

test("in a strict room the menu names it and turns strict off for this room only, with no reload", async () => {
  const { app, room } = await phone();
  await expect.poll(() => strictOf(app, room)).toBe(true);
  const reloads = app.state.tabs.find((tab) => tab.id === app.state.activeId)?.loading;
  app.open("menu");
  const section = page.getByRole("region", { name: copy.strictRoom });
  await expect.element(section).toBeVisible();
  await expect.element(section.getByText(copy.strictRoomHelp)).toBeVisible();
  const off = section.getByRole("button", { name: copy.strictTurnOff });
  await expect.element(off).toHaveAccessibleDescription(copy.strictRoomHelp);
  expect(off.element().getBoundingClientRect().height).toBeGreaterThanOrEqual(44);

  await off.click();
  await expect.poll(() => strictOf(app, room)).toBe(false);
  expect(app.library.spaces.find((space) => space.id === room)?.protection?.strict).toBe("off");
  const done = section.getByText(copy.strictTurnedOff);
  await expect.element(done).toHaveFocus();
  await expect
    .element(section.getByRole("button", { name: copy.strictTurnOff }))
    .not.toBeInTheDocument();
  expect(app.state.tabs.find((tab) => tab.id === app.state.activeId)?.loading).toBe(reloads);
});

test("the keyboard reaches the button from the menu", async () => {
  const { app } = await phone();
  app.open("menu");
  const off = page.getByRole("button", { name: copy.strictTurnOff });
  await expect.element(off).toBeVisible();
  // The strict row sits just before the menu's items, in reading order.
  const first = page.getByRole("button", { name: copy.newTab });
  first.element().focus();
  await pressShiftTab();
  await expect.element(off).toHaveFocus();
  await pressTab();
  await expect.element(first).toHaveFocus();
});

test("an ordinary room's menu has no strict row", async () => {
  const { app } = await phone({ strict: false });
  app.open("menu");
  await expect.element(page.getByRole("button", { name: copy.newTab })).toBeVisible();
  await expect.element(page.getByRole("region", { name: copy.strictRoom })).not.toBeInTheDocument();
});
