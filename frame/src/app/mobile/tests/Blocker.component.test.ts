import { afterEach, expect, test } from "vitest";
import { render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
import "../mobile.css";
import { pressTab } from "$shared/testing/keyboard";
import { MobileController } from "../controller.svelte";
import type { BlockerStatus } from "../ipc";
import { createMockTransport } from "../mock";
import MobileApp from "../MobileApp.svelte";

// Ad and tracker blocking before its rule list is ready: native holds the
// page, and the chrome says why in its place, as a status a screen reader
// announces. In Settings the switch says where blocking stands, and a list
// that could not be made can be tried again from the keyboard.

const SWITCH_NAME = "Block ads and trackers";

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

async function phone(blocker: BlockerStatus) {
  await page.viewport(390, 844);
  const transport = createMockTransport({ blocker });
  const app = new MobileController(transport);
  await app.start();
  dispose = () => app.dispose();
  await render(MobileApp, { app, transport });
  return { app, transport };
}

test("a held page says blocking is getting ready, in a status", async () => {
  await phone("preparing");
  const said = page
    .getByRole("status")
    .filter({ hasText: "Getting ad and tracker blocking ready…" });
  await expect.element(said).toBeVisible();
  // The bars show, so the person can go elsewhere while the page waits.
  await expect.element(page.getByRole("button", { name: "Reload" })).toBeVisible();
});

test("a ready blocker says nothing in the page's place", async () => {
  await phone("ready");
  await expect
    .element(page.getByText("Getting ad and tracker blocking ready…"))
    .not.toBeInTheDocument();
});

test("Settings says blocking is not active, and the keyboard reaches Try again", async () => {
  const { app, transport } = await phone("failed");
  app.open("settings");
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await expect.element(sheet).toBeVisible();
  const note = sheet
    .getByRole("status")
    .filter({ hasText: "Ad and tracker blocking could not start" });
  await expect.element(note).toBeVisible();
  page.getByRole("switch", { name: SWITCH_NAME }).element().focus();
  await pressTab();
  const retry = sheet.getByRole("button", { name: "Try again" });
  await expect.element(retry).toHaveFocus();
  await userEvent.keyboard("{Enter}");
  await expect.poll(() => transport.calls.at(-1)?.command).toBe("blocker_retry");
  await expect.element(note).not.toBeInTheDocument();
  expect(app.state.blocker).toBe("ready");
});

test("Settings says blocking is not on yet while it is late, and it can be tried again", async () => {
  const { app, transport } = await phone("late");
  app.open("settings");
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await expect
    .element(sheet.getByRole("status").filter({ hasText: "Ad and tracker blocking is not on yet" }))
    .toBeVisible();
  page.getByRole("switch", { name: SWITCH_NAME }).element().focus();
  await pressTab();
  const retry = sheet.getByRole("button", { name: "Try again" });
  await expect.element(retry).toHaveFocus();
  await userEvent.keyboard("{Enter}");
  await expect.poll(() => transport.calls.at(-1)?.command).toBe("blocker_retry");
});

test("iPad panes: a held pane says blocking is getting ready, in its own pane", async () => {
  await page.viewport(1180, 820);
  const transport = createMockTransport({ blocker: "preparing", paired: true, device: "iPad" });
  const app = new MobileController(transport);
  await app.start();
  dispose = () => app.dispose();
  const { container } = await render(MobileApp, { app, transport });
  container.style.height = "820px";
  const [, second] = app.openTabs;
  await app.openBeside(second!.id);
  await expect.poll(() => app.split?.shown).toBe(true);
  // Native hides both held views: each pane says why in its place, the
  // focused one as a status a screen reader announces.
  const held = page
    .getByRole("region", { name: /^Pane: / })
    .filter({ hasText: "Getting ad and tracker blocking ready…" });
  await expect.poll(() => held.elements().length).toBe(2);
  const said = page
    .getByRole("status")
    .filter({ hasText: "Getting ad and tracker blocking ready…" });
  await expect.poll(() => said.elements().length).toBe(1);
  // The other pane can still be focused from the keyboard.
  await expect.element(held.getByRole("button", { name: /^Focus pane: / })).toBeInTheDocument();
});
