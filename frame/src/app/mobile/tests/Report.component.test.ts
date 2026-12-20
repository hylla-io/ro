import { afterEach, expect, test } from "vitest";
import { render } from "vitest-browser-svelte";
import { page } from "vitest/browser";
import "../mobile.css";
import { MobileController } from "../controller.svelte";
import { createMockTransport } from "../mock";
import MobileApp from "../MobileApp.svelte";

// Report a fault from Settings on a phone: a named sheet, the caret in the
// first question, 44 point targets, and a tab at GitHub only on the press.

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
  return { app, transport };
}

test("Settings offers both, and the sheet starts in the first question", async () => {
  const { app } = await phone();
  await expect.element(page.getByRole("button", { name: "Suggest a feature…" })).toBeVisible();
  await page.getByRole("button", { name: "Report a fault…" }).click();
  await expect.element(page.getByRole("dialog", { name: "Report a fault" })).toBeVisible();
  await expect.element(page.getByRole("textbox", { name: "What happened?" })).toBeVisible();
  await expect
    .poll(() => document.activeElement)
    .toBe(page.getByRole("textbox", { name: "What happened?" }).element());
  // Done goes back to Settings and keeps nothing.
  await page.getByRole("textbox", { name: "What happened?" }).fill("Private words");
  await page.getByRole("button", { name: "Done" }).click();
  await expect.element(page.getByRole("dialog", { name: "Settings" })).toBeVisible();
  expect(app.reporting).toBeNull();
  await page.getByRole("button", { name: "Report a fault…" }).click();
  await expect.element(page.getByRole("textbox", { name: "What happened?" })).toHaveValue("");
});

test("every control a finger uses is at least 44 points", async () => {
  await phone();
  await page.getByRole("button", { name: "Suggest a feature…" }).click();
  await expect.element(page.getByRole("checkbox", { name: "Add device info" })).toBeEnabled();
  const sheet = page.getByRole("dialog", { name: "Suggest a feature" }).element();
  const targets = [
    ...sheet.querySelectorAll<HTMLElement>(
      "button:not([tabindex='-1']), label:has(input[type='checkbox'])",
    ),
  ];
  expect(targets.length).toBeGreaterThanOrEqual(4);
  for (const target of targets)
    expect(target.getBoundingClientRect().height, target.textContent ?? "").toBeGreaterThanOrEqual(
      44,
    );
});

test("Open GitHub opens one tab at the address shown, with no device info unless ticked", async () => {
  const { transport } = await phone();
  await page.getByRole("button", { name: "Report a fault…" }).click();
  await page.getByRole("textbox", { name: "What happened?" }).fill("Pages flicker");
  await expect
    .element(page.getByRole("textbox", { name: "The device info that would be added" }))
    .toHaveValue("ro version: 0.1.0\nSystem: iOS 26.1\nModel: iPhone17,1");
  await expect
    .element(page.getByText("You can add a screenshot on the GitHub page after it opens."))
    .toBeVisible();
  const before = transport.calls.length;
  await page.getByRole("button", { name: "Open GitHub" }).click();
  await expect
    .poll(() => transport.calls.slice(before).some((call) => call.command === "tab_open"))
    .toBe(true);
  const opened = transport.calls.slice(before).filter((call) => call.command === "tab_open");
  expect(opened).toHaveLength(1);
  const { url, private: isPrivate } = opened[0]!.args as { url: string; private: boolean };
  expect(isPrivate).toBe(false);
  const query = new URL(url).searchParams;
  expect(url.startsWith("https://github.com/hylla-io/ro/issues/new?")).toBe(true);
  expect(query.get("title")).toBe("Pages flicker");
  expect(query.get("body")).toBe("### What happened?\n\nPages flicker");
  expect(query.get("labels")).toBe("fault");
  await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  // The words reached native once: in the address of the tab the person opened.
  const carried = transport.calls.filter((call) =>
    JSON.stringify(call.args ?? null).includes("flicker"),
  );
  expect(carried.map((call) => call.command)).toEqual(["tab_open"]);
});
