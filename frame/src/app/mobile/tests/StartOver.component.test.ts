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

test("a Mac that did not prove it is still first gets nothing, and the phone says so", async () => {
  await phone({ unproven: true });
  const line = page.getByText(/did not prove that it is still your first computer/u);
  await expect.element(line).toBeVisible();
  await expect.element(line).toHaveAttribute("role", "status");
  await expect.element(line).toHaveClass("error");
  expect(copy.unproven("iPhone", "my-mac")).toBe(
    "my-mac did not prove that it is still your first computer. This iPhone sends it no history, tabs or rooms until it does.",
  );
  await expect.element(page.getByText(/^Last synced/u)).not.toBeInTheDocument();
});

test("a group an older ro moved says what to do, before any other state", async () => {
  await phone({ movedByOlder: true, unproven: true });
  const line = page.getByText(copy.movedByOlder);
  await expect.element(line).toBeVisible();
  await expect.element(line).toHaveAttribute("role", "status");
  await expect.element(line).toHaveClass("error");
  expect(copy.movedByOlder).toBe(
    "This group was moved by an older ro. Press Start over on the computer that should be first, then add the others again.",
  );
  await expect.element(page.getByText(/did not prove/u)).not.toBeInTheDocument();
  await expect.element(page.getByRole("button", { name: copy.startOver })).toBeVisible();
});

test("two first computers are said, and the typed code chooses one", async () => {
  await phone({ split: { followed: "my-mac", other: "my-laptop" }, groupChanged: true });
  const line = page.getByText(
    "Two computers say they are first: my-mac and my-laptop. Type your current recovery code to choose.",
  );
  await expect.element(line).toBeVisible();
  await expect.element(line).toHaveAttribute("role", "status");
  await expect.element(page.getByText(copy.groupChanged)).not.toBeInTheDocument();
  const open = page.getByRole("button", { name: copy.typeCode });
  expect((open.element() as HTMLElement).offsetHeight).toBeGreaterThanOrEqual(44);
  (open.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  const field = page.getByRole("textbox", { name: copy.recoveryCode });
  await expect.element(field).toHaveFocus();
  expect((field.element() as HTMLElement).offsetHeight).toBeGreaterThanOrEqual(44);
  await field.fill("old");
  const go = page.getByRole("button", { name: copy.useCode });
  expect((go.element() as HTMLElement).offsetHeight).toBeGreaterThanOrEqual(44);
  await go.click();
  await expect.element(field).toHaveAccessibleDescription(copy.codeProblem.replaced);
  await expect.element(field).toHaveFocus();
  await field.fill("made-up-code");
  await userEvent.keyboard("{Enter}");
  await expect.element(line).not.toBeInTheDocument();
  await expect.element(page.getByText(copy.firstMoved("iPhone", "my-laptop"))).toBeVisible();
  await expect.element(page.getByText(copy.firstSwitched("iPhone"))).toBeInTheDocument();
  expect(document.documentElement.outerHTML).not.toContain("made-up-code");
});

test("a phone that looks takes the code again, and says what else to do after a day", async () => {
  const hint =
    "Still looking after a day. Unlink this iPhone and link it again on my-laptop. Start over unlinks it.";
  await phone({ moved: { name: "my-laptop", out: false } });
  const open = page.getByRole("button", { name: copy.typeCode });
  await expect.element(open).toBeVisible();
  await expect.element(page.getByText(/^Still looking/u)).not.toBeInTheDocument();
  dispose?.();
  document.body.replaceChildren();

  await phone({ moved: { name: "my-laptop", out: false, long: true } });
  await expect.element(page.getByText(copy.firstMoved("iPhone", "my-laptop"))).toBeVisible();
  await expect.element(page.getByText(hint)).toBeVisible();
  await expect.element(page.getByText(hint)).toHaveAttribute("role", "status");
  expect((open.element() as HTMLElement).offsetHeight).toBeGreaterThanOrEqual(44);
  (open.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  const field = page.getByRole("textbox", { name: copy.recoveryCode });
  await expect.element(field).toHaveFocus();
  await expect
    .element(field)
    .toHaveAccessibleDescription(
      "Type your current recovery code. This iPhone then looks for your first computer again at once.",
    );
  await field.fill("made-up-code");
  await userEvent.keyboard("{Enter}");
  await expect
    .element(
      page.getByText(
        "This iPhone looks for your first computer again now. Leave ro open until it is paired.",
      ),
    )
    .toBeInTheDocument();
  await expect.element(open).toHaveFocus();
  // It lasts: the hint stands until the phone is linked.
  await expect.element(page.getByText(hint)).toBeVisible();
  expect(document.documentElement.outerHTML).not.toContain("made-up-code");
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
