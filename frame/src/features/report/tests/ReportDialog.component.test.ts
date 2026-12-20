import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
import * as request from "../lib/request.svelte";
import ReportDialog from "../components/ReportDialog.svelte";
import { pressTab } from "$shared/testing/keyboard";

const native = vi.hoisted(() => ({
  device: vi.fn(async () => ({ version: "1.2.3", system: "macOS 26.1.0", model: "Mac15,3" })),
  crash: vi.fn(async (): Promise<string | null> => null),
  open: vi.fn(async (_url: string, _newTab: boolean) => ({ operation_id: null, accepted: true })),
  modal: vi.fn(async (_open: boolean) => {}),
}));

vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings({
    reportDevice: native.device as never,
    reportCrashNote: native.crash as never,
    browserOpenUrl: native.open as never,
    chromeModal: native.modal,
  });
});

const CRASH = "Last crash, 2026-12-01 10:00:00 UTC:\nro 1.2.3 stopped at a.rs:1:2: bad <url>";

let stored: ReturnType<typeof vi.spyOn>[] = [];
beforeEach(() => {
  stored = [
    vi.spyOn(Storage.prototype, "setItem"),
    vi.spyOn(Storage.prototype, "removeItem"),
    vi.spyOn(Storage.prototype, "clear"),
  ];
});

afterEach(() => {
  request.close();
  native.device.mockClear();
  native.crash.mockReset();
  native.crash.mockResolvedValue(null);
  native.open.mockClear();
  native.modal.mockClear();
});

const dialog = () => page.getByRole("dialog");
const sentBody = () => page.getByRole("textbox", { name: "Text, as sent" });

/** The address's parts, decoded as GitHub reads them. */
function decoded(url: string) {
  const query = new URL(url).searchParams;
  return { title: query.get("title"), body: query.get("body"), labels: query.get("labels") };
}

test("Help opens a named dialog with the caret in the first question", async () => {
  await render(ReportDialog);
  await expect.element(dialog()).not.toBeInTheDocument();
  request.ask("fault");
  await expect.element(dialog()).toBeVisible();
  await expect.element(page.getByRole("dialog", { name: "Report a fault" })).toBeVisible();
  const first = page.getByRole("textbox", { name: "What happened?" });
  await expect.poll(() => document.activeElement).toBe(first.element());
  await expect.element(page.getByRole("textbox", { name: "What did you expect?" })).toBeVisible();
  await expect
    .element(page.getByRole("textbox", { name: "How can we make it happen again?" }))
    .toBeVisible();
  // Pages leave the screen while it is open.
  await expect.poll(() => native.modal.mock.calls.at(-1)).toEqual([true]);
});

test("a suggestion asks what and why", async () => {
  await render(ReportDialog);
  request.ask("feature");
  await expect.element(page.getByRole("dialog", { name: "Suggest a feature" })).toBeVisible();
  await expect
    .element(page.getByRole("textbox", { name: "What do you want to do?" }))
    .toBeVisible();
  await expect.element(page.getByRole("textbox", { name: "Why?" })).toBeVisible();
});

test("the title follows the first line of the first answer until it is changed", async () => {
  await render(ReportDialog);
  request.ask("fault");
  await page.getByRole("textbox", { name: "What happened?" }).fill("The tab went blank\nthen more");
  const title = page.getByRole("textbox", { name: "Title", exact: true });
  await expect.element(title).toHaveValue("The tab went blank");
  await title.fill("Blank tab");
  await page.getByRole("textbox", { name: "What happened?" }).fill("Something else");
  await expect.element(title).toHaveValue("Blank tab");
});

test("device info is off, and shown word for word before it is added", async () => {
  await render(ReportDialog);
  request.ask("fault");
  await page.getByRole("textbox", { name: "What happened?" }).fill("It broke");
  const box = page.getByRole("checkbox", { name: "Add device info" });
  await expect.element(box).not.toBeChecked();
  const shown = page.getByRole("textbox", { name: "The device info that would be added" });
  await expect
    .element(shown)
    .toHaveValue("ro version: 1.2.3\nSystem: macOS 26.1.0\nModel: Mac15,3");
  await expect.element(sentBody()).toHaveValue("### What happened?\n\nIt broke");
  await box.click();
  await expect
    .element(sentBody())
    .toHaveValue(
      "### What happened?\n\nIt broke\n\n### Device\n\n```\nro version: 1.2.3\nSystem: macOS 26.1.0\nModel: Mac15,3\n```",
    );
});

test("the crash note is offered only when there is one, whole, and off", async () => {
  await render(ReportDialog);
  request.ask("fault");
  await expect.element(page.getByRole("checkbox", { name: "Add device info" })).toBeVisible();
  await expect
    .element(page.getByRole("checkbox", { name: "Add the crash note" }))
    .not.toBeInTheDocument();
  request.close();
  await expect.element(dialog()).not.toBeInTheDocument();

  native.crash.mockResolvedValue(CRASH);
  request.ask("fault");
  const box = page.getByRole("checkbox", { name: "Add the crash note" });
  await expect.element(box).not.toBeChecked();
  await expect
    .element(page.getByRole("textbox", { name: "The crash note that would be added" }))
    .toHaveValue(CRASH);
  await expect.element(sentBody()).not.toHaveValue(expect.stringContaining("Last crash"));
  await box.click();
  await expect.element(sentBody()).toHaveValue(expect.stringContaining(CRASH));
});

test("Open GitHub opens exactly what was shown, as a tab, and nothing else", async () => {
  await render(ReportDialog);
  request.ask("fault");
  await page.getByRole("textbox", { name: "What happened?" }).fill("The tab went blank");
  await page.getByRole("textbox", { name: "What did you expect?" }).fill("The page");
  const body = (sentBody().element() as HTMLTextAreaElement).value;
  await expect
    .element(
      page.getByText("This opens GitHub. You need a GitHub account. Your report will be public."),
    )
    .toBeVisible();
  await page.getByRole("button", { name: "Open GitHub" }).click();

  expect(native.open).toHaveBeenCalledOnce();
  const [url, newTab] = native.open.mock.calls[0]!;
  expect(newTab).toBe(true);
  expect(url.startsWith("https://github.com/hylla-io/ro/issues/new?")).toBe(true);
  expect(decoded(url)).toEqual({ title: "The tab went blank", body, labels: "fault" });
  expect(body).toBe(
    "### What happened?\n\nThe tab went blank\n\n### What did you expect?\n\nThe page",
  );
  await expect.element(dialog()).not.toBeInTheDocument();
  expect(request.pending()).toBeNull();
});

test("an empty title asks for one and opens nothing", async () => {
  await render(ReportDialog);
  request.ask("fault");
  await page.getByRole("button", { name: "Open GitHub" }).click();
  expect(native.open).not.toHaveBeenCalled();
  const title = page.getByRole("textbox", { name: "Title", exact: true });
  await expect.element(title).toHaveAttribute("aria-invalid", "true");
  await expect.poll(() => document.activeElement).toBe(title.element());
});

test("Cancel discards everything and stores nothing", async () => {
  await render(ReportDialog);
  request.ask("fault");
  await page.getByRole("textbox", { name: "What happened?" }).fill("Private words");
  await page.getByRole("checkbox", { name: "Add device info" }).click();
  const cookies = document.cookie;
  await page.getByRole("button", { name: "Cancel" }).click();

  await expect.element(dialog()).not.toBeInTheDocument();
  expect(request.pending()).toBeNull();
  expect(native.open).not.toHaveBeenCalled();
  for (const spy of stored) expect(spy).not.toHaveBeenCalled();
  expect(document.cookie).toBe(cookies);
  await expect.poll(() => native.modal.mock.calls.at(-1)).toEqual([false]);

  // Opened again, it starts empty: nothing was kept.
  request.ask("fault");
  await expect.element(page.getByRole("textbox", { name: "What happened?" })).toHaveValue("");
  await expect.element(page.getByRole("checkbox", { name: "Add device info" })).not.toBeChecked();
  await expect.element(page.getByRole("textbox", { name: "Title", exact: true })).toHaveValue("");
});

test("Escape cancels, and focus goes back to what had it", async () => {
  const opener = document.createElement("button");
  opener.textContent = "Before";
  document.body.append(opener);
  try {
    await render(ReportDialog);
    opener.focus();
    request.ask("feature");
    await expect.element(dialog()).toBeVisible();
    await expect
      .poll(() => document.activeElement)
      .toBe(page.getByRole("textbox", { name: "What do you want to do?" }).element());
    await userEvent.keyboard("{Escape}");
    await expect.element(dialog()).not.toBeInTheDocument();
    expect(request.pending()).toBeNull();
    await expect.poll(() => document.activeElement).toBe(opener);
  } finally {
    opener.remove();
  }
});

test("Tab walks the form in reading order, ending on its buttons", async () => {
  await render(ReportDialog);
  request.ask("feature");
  const order = [
    page.getByRole("textbox", { name: "What do you want to do?" }),
    page.getByRole("textbox", { name: "Why?" }),
    page.getByRole("textbox", { name: "Title", exact: true }),
    page.getByRole("checkbox", { name: "Add device info" }),
    page.getByRole("textbox", { name: "The device info that would be added" }),
    page.getByRole("textbox", { name: "Title, as sent" }),
    sentBody(),
    page.getByRole("button", { name: "Cancel" }),
    page.getByRole("button", { name: "Open GitHub" }),
  ];
  await expect.element(order[3]!).toBeVisible();
  await expect.element(order[4]!).toBeVisible();
  await expect.poll(() => document.activeElement).toBe(order[0]!.element());
  for (const next of order.slice(1)) {
    await pressTab();
    expect(document.activeElement).toBe(next.element());
  }
});
