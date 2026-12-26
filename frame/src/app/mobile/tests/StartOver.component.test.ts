import { afterEach, expect, test } from "vitest";
import { render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
import "../mobile.css";
import { MobileController } from "../controller.svelte";
import { copy } from "../copy";
import { createMockTransport, type MockOptions } from "../mock";
import MobileApp from "../MobileApp.svelte";

// Settings › Your devices on the phone: a Mac now in another group is said
// in words, and Start over unpairs after a plain question.

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

async function phone(options: MockOptions = {}) {
  await page.viewport(390, 844);
  const transport = createMockTransport({ paired: true, ...options });
  const app = new MobileController(transport);
  await app.start();
  dispose = () => app.dispose();
  await render(MobileApp, { app, transport });
  app.open("settings");
  return { app, transport };
}

test("a Mac now in another group says to pair again, before any other state", async () => {
  const { transport } = await phone({ groupChanged: true });
  const line = page.getByText(copy.groupChanged);
  await expect.element(line).toBeVisible();
  // A polite status, styled as a problem but said in words.
  await expect.element(line).toHaveAttribute("role", "status");
  await expect.element(line).toHaveClass("error");
  expect(copy.groupChanged).toBe("This phone's computer changed its group. Pair again.");
  await expect.element(page.getByText(/^Last synced/u)).not.toBeInTheDocument();
  expect(transport.snapshot().sync.groupChanged).toBe(true);
});

test("a phone the new first computer did not keep says so, and what to do", async () => {
  await phone({ moved: { name: "my-laptop", out: true }, groupChanged: true });
  const line = page.getByText(copy.outOfGroup("iPhone", "my-laptop"));
  await expect.element(line).toBeVisible();
  await expect.element(line).toHaveAttribute("role", "status");
  await expect.element(line).toHaveClass("error");
  expect(copy.outOfGroup("iPhone", "my-laptop")).toBe(
    "This iPhone is no longer in your group. my-laptop is the first computer now. To come back, start over, then pair on my-laptop.",
  );
  await expect.element(page.getByText(/^Last synced/u)).not.toBeInTheDocument();
  await expect.element(page.getByRole("button", { name: copy.startOver })).toBeVisible();
});

test("a phone that looks for the new first computer asks for nothing", async () => {
  await phone({ moved: { out: false }, device: "iPad" });
  const line = page.getByText(copy.firstMoved("iPad", null));
  await expect.element(line).toBeVisible();
  await expect.element(line).not.toHaveClass("error");
});

test("without a group change the status says how sync stands", async () => {
  await phone();
  await expect.element(page.getByText(/^Last synced/u)).toBeVisible();
  await expect.element(page.getByText(copy.groupChanged)).not.toBeInTheDocument();
});

test("Start over asks first, then unpairs and says so", async () => {
  const { app, transport } = await phone();
  const button = page.getByRole("button", { name: copy.startOver, exact: true });
  await expect.element(button).toBeVisible();
  expect((button.element() as HTMLElement).offsetHeight).toBeGreaterThanOrEqual(44);
  (button.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  expect(copy.startOverConfirm).toBe(
    "Start over takes this phone out of your group for good. It stops syncing until you pair it again. Your history stays on this phone.",
  );
  await expect.element(page.getByText(copy.startOverConfirm)).toBeVisible();
  const confirm = page.getByRole("button", { name: copy.startOver, exact: true });
  // Focus lands on the question's own button, which the question describes.
  await expect.element(confirm).toHaveFocus();
  await expect.element(confirm).toHaveAccessibleDescription(copy.startOverConfirm);
  expect((confirm.element() as HTMLElement).offsetHeight).toBeGreaterThanOrEqual(44);

  // Cancel changes nothing and gives the focus back.
  await page.getByRole("button", { name: copy.cancel, exact: true }).click();
  expect(transport.calls.some((call) => call.command === "sync_unpair")).toBe(false);
  await expect.element(page.getByText(copy.startOverConfirm)).not.toBeInTheDocument();
  await expect
    .element(page.getByRole("button", { name: copy.startOver, exact: true }))
    .toHaveFocus();

  await userEvent.keyboard("{Enter}");
  await userEvent.keyboard("{Enter}");
  await expect
    .poll(() => transport.calls.some((call) => call.command === "sync_unpair"))
    .toBe(true);
  await expect.poll(() => app.state.sync.paired).toBe(false);
  const said = page.getByText(copy.startedOver);
  await expect.element(said).toBeInTheDocument();
  await expect.element(said).toHaveAttribute("role", "status");
  await expect.element(page.getByRole("button", { name: copy.scanCode })).toHaveFocus();
});
