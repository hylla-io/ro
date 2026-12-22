import { afterEach, expect, test } from "vitest";
import { render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
import "../mobile.css";
import { pressTab } from "$shared/testing/keyboard";
import { MobileController } from "../controller.svelte";
import { createMockTransport } from "../mock";
import MobileApp from "../MobileApp.svelte";

// Copy link on a phone hands on the address without its tracking codes, and
// the menu offers it with them only when some were taken out. Native decides
// (the mock stands in with utm_source); the switch in Settings turns it off.

const TRACKED = "https://shop.example/b?utm_source=x&id=7";
const CLEAN = "https://shop.example/b?id=7";
const SWITCH_NAME = "Copy links without tracking codes";

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

async function phone(url: string) {
  const written: string[] = [];
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText: async (text: string) => void written.push(text) },
  });
  await page.viewport(390, 844);
  const transport = createMockTransport();
  const app = new MobileController(transport);
  await app.start();
  dispose = () => app.dispose();
  await render(MobileApp, { app, transport });
  await transport.invoke("tab_navigate", { id: app.state.activeId!, input: url });
  await expect.poll(() => app.activeTab?.url).toBe(url);
  return { app, written };
}

test("Copy link copies the address without tracking codes, and the menu offers it with them", async () => {
  const { app, written } = await phone(TRACKED);
  app.open("menu");
  const withCodes = page.getByRole("button", { name: "Copy link with tracking codes" });
  await expect.element(withCodes).toBeVisible();
  await page.getByRole("button", { name: "Copy link", exact: true }).click();
  await expect.poll(() => written).toEqual([CLEAN]);
  await expect.element(page.getByText("Link copied")).toBeVisible();

  app.open("menu");
  await page.getByRole("button", { name: "Copy link with tracking codes" }).click();
  await expect.poll(() => written).toEqual([CLEAN, TRACKED]);
});

test("an address without tracking codes has no second copy item", async () => {
  const { app, written } = await phone(CLEAN);
  app.open("menu");
  const copyLink = page.getByRole("button", { name: "Copy link", exact: true });
  await expect.element(copyLink).toBeVisible();
  // The answer has come back by the time the copy goes out.
  await copyLink.click();
  await expect.poll(() => written).toEqual([CLEAN]);
  app.open("menu");
  await expect.element(page.getByRole("button", { name: "Copy link", exact: true })).toBeVisible();
  await expect
    .element(page.getByRole("button", { name: "Copy link with tracking codes" }))
    .not.toBeInTheDocument();
});

test("with the switch off, Copy link keeps the codes and the second item goes", async () => {
  const { app, written } = await phone(TRACKED);
  app.open("settings");
  const toggle = page.getByRole("switch", { name: SWITCH_NAME });
  await expect.element(toggle).toBeChecked();
  await toggle.click();
  await expect.poll(() => app.state.settings.copyCleanLinks).toBe(false);
  app.open("menu");
  await page.getByRole("button", { name: "Copy link", exact: true }).click();
  await expect.poll(() => written).toEqual([TRACKED]);
  app.open("menu");
  await expect.element(page.getByRole("button", { name: "Copy link", exact: true })).toBeVisible();
  await expect
    .element(page.getByRole("button", { name: "Copy link with tracking codes" }))
    .not.toBeInTheDocument();
});

test("the switch explains itself, follows code removal for the keyboard, and Space toggles it", async () => {
  const { app } = await phone(CLEAN);
  app.open("settings");
  const sheet = page.getByRole("dialog", { name: "Settings" });
  await expect.element(sheet).toBeVisible();
  expect(sheet.element().textContent).toContain("On until you turn it off.");
  const codes = page.getByRole("switch", { name: "Remove tracking codes from links" });
  codes.element().focus();
  await expect.element(codes).toHaveFocus();
  await pressTab();
  await expect.element(page.getByRole("switch", { name: SWITCH_NAME })).toHaveFocus();
  await userEvent.keyboard(" ");
  await expect.poll(() => app.state.settings.copyCleanLinks).toBe(false);
});
