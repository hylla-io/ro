import { afterEach, expect, test } from "vitest";
import { render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
import "../mobile.css";
import { pressShiftTab, pressTab } from "$shared/testing/keyboard";
import { MobileController } from "../controller.svelte";
import { copy } from "../copy";
import { createMockTransport } from "../mock";
import MobileApp from "../MobileApp.svelte";

// ro's notice in place of a page without https on the phone: named, "Go
// back" focused, both buttons 44 points tall and working by keyboard and
// touch. The mock stands in for native's rule (`ro_core::https_warning`).

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

async function phone({ warn = true } = {}) {
  await page.viewport(390, 844);
  const transport = createMockTransport({ paired: true });
  const app = new MobileController(transport);
  await app.start();
  dispose = () => app.dispose();
  await render(MobileApp, { app, transport });
  const id = app.state.activeId!;
  await transport.invoke("tab_navigate", { id, input: "https://news.example/" });
  await expect.poll(() => app.activeTab?.url).toBe("https://news.example/");
  if (warn) await app.setHttpsWarning(true);
  return { app, transport, id };
}

const notice = () => page.getByRole("region", { name: copy.notPrivateTitle });

test("off at first: a page without https opens as before", async () => {
  const { app, transport, id } = await phone({ warn: false });
  expect(app.state.settings.httpsWarning).toBe(false);
  await transport.invoke("tab_navigate", { id, input: "http://plain.example/" });
  await expect.poll(() => app.activeTab?.url).toBe("http://plain.example/");
  expect(notice().query()).toBeNull();
});

test("with the warning on, the notice says what and why, Go back focused, 44 points tall", async () => {
  const { app, transport, id } = await phone();
  await transport.invoke("tab_navigate", { id, input: "http://plain.example/" });
  await expect.element(notice()).toBeVisible();
  await expect.element(notice()).toMatchTextContent(copy.notPrivateBody);
  await expect.element(notice()).toMatchTextContent("plain.example");
  const back = page.getByRole("button", { name: copy.notPrivateGoBack });
  const open = page.getByRole("button", { name: copy.notPrivateOpen });
  await expect.element(back).toHaveFocus();
  await expect.element(back).toHaveAccessibleDescription(copy.notPrivateBody);
  await expect.element(open).toHaveAccessibleDescription(copy.notPrivateOpenHelp("plain.example"));
  for (const button of [back, open])
    expect(button.element().getBoundingClientRect().height).toBeGreaterThanOrEqual(44);
  expect(app.notPrivate).toBe("http://plain.example/");
  expect(app.failure).toBeNull();
});

test("Go back by keyboard shows the page that was there", async () => {
  const { app, transport, id } = await phone();
  await transport.invoke("tab_navigate", { id, input: "http://plain.example/" });
  await expect.element(page.getByRole("button", { name: copy.notPrivateGoBack })).toHaveFocus();
  await pressTab();
  await expect.element(page.getByRole("button", { name: copy.notPrivateOpen })).toHaveFocus();
  await pressShiftTab();
  await userEvent.keyboard("{Enter}");
  await expect.poll(() => app.activeTab?.url).toBe("https://news.example/");
  expect(notice().query()).toBeNull();
});

test("Open anyway loads the page and allows its host in this room", async () => {
  const { app, transport, id } = await phone();
  await transport.invoke("tab_navigate", { id, input: "http://plain.example/" });
  await page.getByRole("button", { name: copy.notPrivateOpen }).click();
  await expect.poll(() => app.activeTab?.url).toBe("http://plain.example/");
  expect(notice().query()).toBeNull();
  await transport.invoke("tab_navigate", { id, input: "http://plain.example/other" });
  await expect.poll(() => app.activeTab?.url).toBe("http://plain.example/other");
  expect(notice().query()).toBeNull();
});

test("the own network gets no warning", async () => {
  const { app, transport, id } = await phone();
  for (const input of ["http://localhost:5173/", "http://nas.local/", "http://mac.tail1.ts.net/"]) {
    await transport.invoke("tab_navigate", { id, input });
    await expect.poll(() => app.activeTab?.url).toBe(input);
    expect(notice().query()).toBeNull();
  }
});

test("the setting is a named switch under Privacy, off at first, and says what it does", async () => {
  const { app } = await phone({ warn: false });
  app.open("settings");
  const toggle = page.getByRole("switch", { name: copy.httpsWarning });
  await expect.element(toggle).not.toBeChecked();
  await expect.element(toggle).toHaveAccessibleDescription(copy.httpsWarningHelp);
  await toggle.click();
  await expect.poll(() => app.state.settings.httpsWarning).toBe(true);
});
