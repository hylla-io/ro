import { afterEach, expect, test } from "vitest";
import { render } from "vitest-browser-svelte";
import { page } from "vitest/browser";
import "../mobile.css";
import { MobileController } from "../controller.svelte";
import { createMockTransport } from "../mock";
import MobileApp from "../MobileApp.svelte";
import { pressTab } from "$shared/testing/keyboard";

// The bar a screenshot brings: named, heard politely, never taking the
// focus, 44 point targets, its button opening the report with the picture
// first, and a setting that turns it off.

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
  return { app, transport };
}

const bar = () => page.getByRole("group", { name: "Report a fault with this picture?" });

test("a screenshot brings the bar, heard politely, and the focus stays where it was", async () => {
  const { transport } = await phone();
  const live = [...document.querySelectorAll<HTMLElement>("[role='status'][aria-live='polite']")];
  // The live region is there before the bar, and empty.
  const heard = live.find((region) => region.classList.contains("sr-only"))!;
  expect(heard.textContent).toBe("");
  const focused = document.activeElement;
  transport.command("screenshot");
  await expect.element(bar()).toBeVisible();
  expect(heard.textContent).toBe("Report a fault with this picture?");
  expect(document.activeElement).toBe(focused);
  for (const target of [
    page.getByRole("button", { name: "Report a fault", exact: true }),
    page.getByRole("button", { name: "Close", exact: true }),
  ]) {
    const box = target.element().getBoundingClientRect();
    expect(box.height).toBeGreaterThanOrEqual(44);
    expect(box.width).toBeGreaterThanOrEqual(44);
  }
  await page.getByRole("button", { name: "Close", exact: true }).click();
  await expect.element(bar()).not.toBeInTheDocument();
  expect(heard.textContent).toBe("");
});

test("its button opens the report with the picture asked for first", async () => {
  const { transport } = await phone();
  transport.command("screenshot");
  await page.getByRole("button", { name: "Report a fault", exact: true }).click();
  await expect.element(bar()).not.toBeInTheDocument();
  const sheet = page.getByRole("dialog", { name: "Report a fault" });
  await expect.element(sheet).toBeVisible();
  const add = page.getByRole("button", { name: "Add a picture…" });
  const first = page.getByRole("textbox", { name: "What happened?" });
  await expect.element(add).toBeVisible();
  // The picture comes before the first question.
  expect(
    add.element().compareDocumentPosition(first.element()) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
});

test("the keyboard reaches both controls, and leaving keeps the bar a little", async () => {
  const { app, transport } = await phone();
  transport.command("screenshot");
  await expect.element(bar()).toBeVisible();
  const report = page.getByRole("button", { name: "Report a fault", exact: true });
  (report.element() as HTMLElement).focus();
  expect(app.offer.kind).toBe("held");
  await pressTab();
  expect(document.activeElement).toBe(
    page.getByRole("button", { name: "Close", exact: true }).element(),
  );
  expect(app.offer.kind).toBe("held");
  (document.activeElement as HTMLElement).blur();
  expect(app.offer.kind).toBe("shown");
});

test("Settings turns it off, and then a screenshot brings nothing", async () => {
  const { app, transport } = await phone();
  app.open("settings");
  const toggle = page.getByRole("switch", { name: "Offer a report after a screenshot" });
  await expect.element(toggle).toBeChecked();
  await expect
    .element(
      page.getByText(
        "After you take a screenshot in ro, a small bar asks if you want to report a fault. ro does not see the screenshot: you pick it yourself.",
      ),
    )
    .toBeVisible();
  await toggle.click();
  await expect.poll(() => app.state.settings.reportAfterScreenshot).toBe(false);
  app.close();
  transport.command("screenshot");
  await expect.element(bar()).not.toBeInTheDocument();
});
