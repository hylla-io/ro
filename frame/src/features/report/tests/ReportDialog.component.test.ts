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

/** The address's parts, decoded as GitHub reads them, in order. */
function decoded(url: string) {
  return [...new URL(url).searchParams.entries()];
}

/** A small PNG, as a screenshot would be. */
async function png(name = "shot.png"): Promise<File> {
  const canvas = document.createElement("canvas");
  canvas.width = 40;
  canvas.height = 20;
  const context = canvas.getContext("2d")!;
  context.fillStyle = "#c00";
  context.fillRect(0, 0, 40, 20);
  const blob = await new Promise<Blob>((done) => canvas.toBlob((made) => done(made!), "image/png"));
  return new File([blob], name, { type: "image/png" });
}

const chooser = () =>
  document.querySelector<HTMLInputElement>(".report-dialog input[type='file']")!;

/** The clipboard, watched: what was written, and nothing reaches the system's. */
function watchClipboard() {
  const pictures: Blob[] = [];
  const texts: string[] = [];
  const write = vi.spyOn(navigator.clipboard, "write").mockImplementation(async (items) => {
    for (const item of items) pictures.push(await item.getType("image/png"));
  });
  const writeText = vi.spyOn(navigator.clipboard, "writeText").mockImplementation(async (text) => {
    texts.push(text);
  });
  return { pictures, texts, write, writeText };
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

test("a feature request asks what and why, and offers no device facts", async () => {
  await render(ReportDialog);
  request.ask("feature");
  await expect.element(page.getByRole("dialog", { name: "Ask for a feature" })).toBeVisible();
  await expect
    .element(page.getByRole("checkbox", { name: "Add device info" }))
    .not.toBeInTheDocument();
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
  const clipboard = watchClipboard();
  await page.getByRole("button", { name: "Open GitHub" }).click();

  expect(native.open).toHaveBeenCalledOnce();
  const [url, newTab] = native.open.mock.calls[0]!;
  expect(newTab).toBe(true);
  expect(url.startsWith("https://github.com/hylla-io/ro/issues/new?")).toBe(true);
  // The fault form, which gives the "bug" label; each answer in its field.
  expect(decoded(url)).toEqual([
    ["template", "bug_report.yml"],
    ["title", "The tab went blank"],
    ["what-happened", "The tab went blank"],
    ["expected", "The page"],
  ]);
  expect(body).toBe(
    "### What happened?\n\nThe tab went blank\n\n### What did you expect?\n\nThe page",
  );
  // Nothing to paste: nothing copied, and the sheet is done.
  expect(clipboard.write).not.toHaveBeenCalled();
  expect(clipboard.writeText).not.toHaveBeenCalled();
  await expect.element(dialog()).not.toBeInTheDocument();
  expect(request.pending()).toBeNull();
});

test("a feature request opens the feature form", async () => {
  await render(ReportDialog);
  request.ask("feature");
  await page.getByRole("textbox", { name: "What do you want to do?" }).fill("Colour my tabs");
  await page.getByRole("textbox", { name: "Why?" }).fill("I have many");
  await page.getByRole("button", { name: "Open GitHub" }).click();
  expect(decoded(native.open.mock.calls[0]![0])).toEqual([
    ["template", "feature_request.yml"],
    ["title", "Colour my tabs"],
    ["proposal", "Colour my tabs"],
    ["problem", "I have many"],
  ]);
});

test("a picture is shown, copied on Open GitHub, and the sheet says to paste it", async () => {
  const clipboard = watchClipboard();
  const opener = document.createElement("button");
  opener.textContent = "Before";
  document.body.append(opener);
  try {
    await render(ReportDialog);
    opener.focus();
    request.ask("fault");
    await page.getByRole("textbox", { name: "What happened?" }).fill("Pages flicker");
    await expect
      .element(page.getByText("A screenshot helps. You can also paste one here."))
      .toBeVisible();
    await expect.element(page.getByRole("group", { name: "Picture" })).toBeVisible();
    const shot = await png();
    await userEvent.upload(chooser(), shot);

    const thumb = page.getByRole("img", { name: "The picture you added" });
    await expect.element(thumb).toBeVisible();
    await expect
      .element(page.getByRole("status").filter({ hasText: "Picture added." }))
      .toBeInTheDocument();
    // The focus moves to what replaced the button it was on.
    await expect
      .poll(() => document.activeElement)
      .toBe(page.getByRole("button", { name: "Remove picture" }).element());
    await expect
      .element(
        page.getByText(
          "When you open GitHub, ro copies this picture. You paste it into the page there. ro does not upload it.",
        ),
      )
      .toBeVisible();
    // The picture is in no address and in no text that is sent.
    expect(sentBody().element()).not.toHaveValue(expect.stringContaining("png"));

    await page.getByRole("button", { name: "Open GitHub" }).click();
    expect(native.open).toHaveBeenCalledOnce();
    expect(native.open.mock.calls[0]![0]).not.toContain("blob");
    await expect.poll(() => clipboard.pictures.length).toBe(1);
    expect(clipboard.pictures[0]!.type).toBe("image/png");
    expect(clipboard.pictures[0]!.size).toBe(shot.size);

    // The sheet stays, says what to do, and puts the focus on what it says.
    const heading = page.getByRole("heading", { name: "Now paste it on GitHub" });
    await expect.element(heading).toBeVisible();
    await expect.poll(() => document.activeElement).toBe(heading.element());
    await expect
      .element(page.getByText("Your picture is copied. Paste it into the page that opens."))
      .toBeVisible();
    await page.getByRole("button", { name: "Copy picture again" }).click();
    await expect.poll(() => clipboard.pictures.length).toBe(2);
    await expect
      .element(page.getByRole("status").filter({ hasText: "Copied." }))
      .toBeInTheDocument();
    expect(native.open).toHaveBeenCalledOnce();

    await page.getByRole("button", { name: "Done" }).click();
    await expect.element(dialog()).not.toBeInTheDocument();
    expect(request.pending()).toBeNull();
    await expect.poll(() => document.activeElement).toBe(opener);
    for (const spy of stored) expect(spy).not.toHaveBeenCalled();
  } finally {
    opener.remove();
  }
});

test("a picture pasted into the form is added; Remove takes it away", async () => {
  await render(ReportDialog);
  request.ask("fault");
  const answer = page.getByRole("textbox", { name: "What happened?" });
  await answer.fill("Pages flicker");
  const data = new DataTransfer();
  data.items.add(await png());
  const paste = new ClipboardEvent("paste", {
    clipboardData: data,
    bubbles: true,
    cancelable: true,
  });
  answer.element().dispatchEvent(paste);
  expect(paste.defaultPrevented).toBe(true);
  await expect.element(page.getByRole("img", { name: "The picture you added" })).toBeVisible();
  await page.getByRole("button", { name: "Remove picture" }).click();
  await expect
    .element(page.getByRole("img", { name: "The picture you added" }))
    .not.toBeInTheDocument();
  await expect
    .element(page.getByRole("status").filter({ hasText: "Picture removed." }))
    .toBeInTheDocument();
  await expect
    .poll(() => document.activeElement)
    .toBe(page.getByRole("button", { name: "Add a picture…" }).element());
  // Text pasted is text: the form leaves it alone.
  const words = new DataTransfer();
  words.setData("text/plain", "words");
  const text = new ClipboardEvent("paste", {
    clipboardData: words,
    bubbles: true,
    cancelable: true,
  });
  answer.element().dispatchEvent(text);
  expect(text.defaultPrevented).toBe(false);
});

test("a file that is no picture says so and adds nothing", async () => {
  await render(ReportDialog);
  request.ask("fault");
  await expect.element(page.getByRole("button", { name: "Add a picture…" })).toBeVisible();
  await userEvent.upload(chooser(), new File(["not a picture"], "a.png", { type: "image/png" }));
  await expect
    .element(
      page
        .getByRole("alert")
        .filter({ hasText: "ro could not read this picture. Try another one." }),
    )
    .toBeVisible();
  await expect
    .element(page.getByRole("img", { name: "The picture you added" }))
    .not.toBeInTheDocument();
});

test("words too long for a link open the form and go whole by the clipboard", async () => {
  const clipboard = watchClipboard();
  await render(ReportDialog);
  request.ask("fault");
  const words = "word ".repeat(2000).trim();
  await page.getByRole("textbox", { name: "What happened?" }).fill(words);
  await page.getByRole("textbox", { name: "Title", exact: true }).fill("Long one");
  await expect
    .element(
      page.getByText(
        "This is too long for a link. When you open GitHub, ro copies your words, and you paste them into the page there.",
      ),
    )
    .toBeVisible();
  await page.getByRole("button", { name: "Open GitHub" }).click();
  expect(native.open).toHaveBeenCalledOnce();
  const url = native.open.mock.calls[0]![0];
  expect(url.length).toBeLessThanOrEqual(7000);
  expect(decoded(url)).toEqual([
    ["template", "bug_report.yml"],
    ["title", "Long one"],
  ]);
  await expect.poll(() => clipboard.texts).toEqual([`### What happened?\n\n${words}`]);
  await expect
    .element(
      page.getByText(
        "Your words are too long for a link, so ro copied them. Paste them into the page that opens.",
      ),
    )
    .toBeVisible();
  await page.getByRole("button", { name: "Copy words again" }).click();
  await expect.poll(() => clipboard.texts.length).toBe(2);
});

test("a copy the system refuses says so, and the button tries again", async () => {
  const refused = vi.spyOn(navigator.clipboard, "write").mockRejectedValue(new Error("denied"));
  await render(ReportDialog);
  request.ask("fault");
  await page.getByRole("textbox", { name: "What happened?" }).fill("Pages flicker");
  await userEvent.upload(chooser(), await png());
  await expect.element(page.getByRole("img", { name: "The picture you added" })).toBeVisible();
  await page.getByRole("button", { name: "Open GitHub" }).click();
  await expect
    .element(page.getByRole("alert").filter({ hasText: "ro could not copy it." }))
    .toBeVisible();
  refused.mockResolvedValue(undefined);
  await page.getByRole("button", { name: "Copy picture again" }).click();
  await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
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
    page.getByRole("button", { name: "Add a picture…" }),
    page.getByRole("textbox", { name: "Title, as sent" }),
    sentBody(),
    page.getByRole("button", { name: "Cancel" }),
    page.getByRole("button", { name: "Open GitHub" }),
  ];
  await expect.element(order[3]!).toBeVisible();
  await expect.poll(() => document.activeElement).toBe(order[0]!.element());
  for (const next of order.slice(1)) {
    await pressTab();
    expect(document.activeElement).toBe(next.element());
  }
});
