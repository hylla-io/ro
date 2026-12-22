import { afterEach, expect, test } from "vitest";
import { render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
import "../mobile.css";
import { pressTab } from "$shared/testing/keyboard";
import { MobileController } from "../controller.svelte";
import { createMockTransport } from "../mock";
import MobileApp from "../MobileApp.svelte";

// Settings › Sync shows this device's name, which the person can change
// from the keyboard, and the name of the Mac it is paired with. Native keeps
// the name rules; the mock stands in for them.

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

async function settings(device: "iPhone" | "iPad", paired = true) {
  await page.viewport(device === "iPad" ? 1024 : 390, device === "iPad" ? 768 : 844);
  const transport = createMockTransport({ device, paired });
  const app = new MobileController(transport);
  await app.start();
  dispose = () => app.dispose();
  await render(MobileApp, { app, transport });
  app.open("settings");
  return app;
}

test("this iPhone shows its name and the Mac's, and the keyboard renames it", async () => {
  const app = await settings("iPhone");
  await expect.element(page.getByText("This iPhone")).toBeVisible();
  await expect.element(page.getByText("Paired with MacBook Pro")).toBeVisible();
  const rename = page.getByRole("button", { name: "Rename this iPhone" });
  await expect.element(rename).toBeVisible();
  (rename.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  const field = page.getByRole("textbox", { name: "Name" });
  await expect.element(field).toHaveFocus();
  await expect.element(field).toHaveValue("iPhone");
  await userEvent.keyboard("Pocket{Enter}");
  await expect.poll(() => app.state.deviceName).toBe("Pocket");
  await expect.element(field).not.toBeInTheDocument();
  await expect.element(rename).toHaveFocus();
  await expect.element(page.getByText("Pocket", { exact: true })).toBeVisible();
  await expect
    .element(page.getByRole("status").filter({ hasText: "This iPhone is now called Pocket." }))
    .toBeInTheDocument();
});

test("a refused name says why at the field, and Escape keeps the name", async () => {
  const app = await settings("iPad");
  const rename = page.getByRole("button", { name: "Rename this iPad" });
  await rename.click();
  const field = page.getByRole("textbox", { name: "Name" });
  await field.fill("   ");
  await page.getByRole("button", { name: "Save" }).click();
  await expect.element(field).toHaveAttribute("aria-invalid", "true");
  await expect.element(field).toHaveAccessibleDescription("Enter a name.");
  await expect.element(field).toHaveFocus();
  await field.fill("A name far longer than forty characters for sure");
  await userEvent.keyboard("{Enter}");
  await expect.element(field).toHaveAccessibleDescription("Use 40 characters or fewer.");
  await userEvent.keyboard("{Escape}");
  await expect.element(field).not.toBeInTheDocument();
  await expect.element(rename).toHaveFocus();
  expect(app.state.deviceName).toBe("iPad");
});

test("the rename button is reached by the keyboard after the Sync heading", async () => {
  await settings("iPhone", false);
  const rename = page.getByRole("button", { name: "Rename this iPhone" });
  await expect.element(rename).toBeVisible();
  // Walk from the control before it: the rename button is the next stop.
  const before = [...document.querySelectorAll<HTMLElement>("button, input, [role=switch]")];
  const at = before.indexOf(rename.element() as HTMLElement);
  before[at - 1]!.focus();
  await pressTab();
  await expect.element(rename).toHaveFocus();
});
