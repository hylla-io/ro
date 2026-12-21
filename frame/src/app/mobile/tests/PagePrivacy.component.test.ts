import { afterEach, expect, test } from "vitest";
import { render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
import "../mobile.css";
import { pressTab } from "$shared/testing/keyboard";
import { MobileController } from "../controller.svelte";
import { createMockTransport } from "../mock";
import MobileApp from "../MobileApp.svelte";

// Settings on a phone: the two page privacy choices are named switches (the
// signal on by default, code removal off) and reached by the keyboard.

const GPC_NAME = "Tell sites not to sell or share my data (Global Privacy Control)";
const CODES_NAME = "Remove tracking codes from links";

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

async function phone() {
  await page.viewport(390, 844);
  const transport = createMockTransport();
  const app = new MobileController(transport);
  await app.start();
  dispose = () => app.dispose();
  await render(MobileApp, { app, transport });
  app.open("settings");
  await expect.element(page.getByRole("dialog", { name: "Settings" })).toBeVisible();
  return { app, transport };
}

test("the signal is on and code removal off by default, and both explain themselves", async () => {
  await phone();
  await expect.element(page.getByRole("switch", { name: GPC_NAME })).toBeChecked();
  await expect.element(page.getByRole("switch", { name: CODES_NAME })).not.toBeChecked();
  const sheet = page.getByRole("dialog", { name: "Settings" }).element();
  expect(sheet.textContent).toContain("Needs iOS or iPadOS 27 or later");
  expect(sheet.textContent).toContain("Off until you turn it on.");
  expect(sheet.textContent).toContain("such as utm_source and fbclid");
});

test("a tap turns one on without touching the other, and back off", async () => {
  const { app } = await phone();
  await page.getByRole("switch", { name: CODES_NAME }).click();
  await expect.poll(() => app.state.settings.removeTrackingCodes).toBe(true);
  expect(app.state.settings.globalPrivacyControl).toBe(true);
  await page.getByRole("switch", { name: CODES_NAME }).click();
  await expect.poll(() => app.state.settings.removeTrackingCodes).toBe(false);
});

test("the keyboard moves from one switch to the next and Space toggles it", async () => {
  const { app } = await phone();
  const gpc = page.getByRole("switch", { name: GPC_NAME });
  gpc.element().focus();
  await expect.element(gpc).toHaveFocus();
  await pressTab();
  await expect.element(page.getByRole("switch", { name: CODES_NAME })).toHaveFocus();
  await userEvent.keyboard(" ");
  await expect.poll(() => app.state.settings.removeTrackingCodes).toBe(true);
});
