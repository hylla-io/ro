import { afterEach, expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
import type { TabFailure } from "$shared/ipc/bindings";
import { pressShiftTab, pressTab } from "$shared/testing/keyboard";
import { tabFixture } from "$shared/testing/fixtures";
import NavigationError from "../components/NavigationError.svelte";

// ro's own notice in place of a page without https: named, with "Go back"
// focused first, and both buttons reachable and working from the keyboard.

const left = vi.hoisted(() => vi.fn(async () => ({ accepted: true, operation_id: null })));
const opened = vi.hoisted(() =>
  vi.fn(async (_id: string, _url: string) => ({ accepted: true, operation_id: null })),
);

vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings({
    tabsLeaveBlockedPage: left as never,
    tabsContinuePastBlock: opened as never,
  });
});

afterEach(() => {
  left.mockClear();
  opened.mockClear();
});

const NOT_PRIVATE: TabFailure = {
  url: "http://plain.example/news",
  reason: "blocked",
  blocked: "not_private",
  can_continue: true,
  covers_page: true,
};

function show(failure: TabFailure = NOT_PRIVATE) {
  const tab = tabFixture({ id: "tab-7", url: "https://news.example/", failure });
  return render(NavigationError, { tab, failure });
}

test("the notice says what it is and why, with Go back focused", async () => {
  show();
  const notice = page.getByRole("region", { name: "This page is not private" });
  await expect.element(notice).toBeVisible();
  await expect
    .element(page.getByRole("heading", { level: 1 }))
    .toHaveTextContent("This page is not private");
  await expect
    .element(notice)
    .toMatchTextContent(
      "It does not use https, so anyone on the network can read it and change it.",
    );
  await expect.element(notice).toMatchTextContent("plain.example");
  const back = page.getByRole("button", { name: "Go back" });
  await expect.element(back).toHaveFocus();
  await expect
    .element(back)
    .toHaveAccessibleDescription(
      "It does not use https, so anyone on the network can read it and change it.",
    );
  await expect
    .element(page.getByRole("button", { name: "Open anyway" }))
    .toHaveAccessibleDescription(
      "Open anyway allows plain.example in this room until you quit ro.",
    );
  // Not the lists' wording or their button.
  expect(page.getByRole("button", { name: "Continue anyway" }).query()).toBeNull();
  expect(page.getByRole("alert").query()).toBeNull();
});

test("Return on the focused Go back leaves the notice", async () => {
  show();
  await expect.element(page.getByRole("button", { name: "Go back" })).toHaveFocus();
  await userEvent.keyboard("{Enter}");
  expect(left).toHaveBeenCalledExactlyOnceWith("tab-7");
  expect(opened).not.toHaveBeenCalled();
});

test("the keyboard reaches Open anyway next, and it lifts only the address shown", async () => {
  show();
  await expect.element(page.getByRole("button", { name: "Go back" })).toHaveFocus();
  await pressTab();
  const open = page.getByRole("button", { name: "Open anyway" });
  await expect.element(open).toHaveFocus();
  await pressShiftTab();
  await expect.element(page.getByRole("button", { name: "Go back" })).toHaveFocus();
  await pressTab();
  await userEvent.keyboard(" ");
  expect(opened).toHaveBeenCalledExactlyOnceWith("tab-7", "http://plain.example/news");
  expect(left).not.toHaveBeenCalled();
});

test("both buttons work by pointer", async () => {
  show();
  await page.getByRole("button", { name: "Open anyway" }).click();
  expect(opened).toHaveBeenCalledExactlyOnceWith("tab-7", "http://plain.example/news");
  await page.getByRole("button", { name: "Go back" }).click();
  expect(left).toHaveBeenCalledExactlyOnceWith("tab-7");
});

test("a choice that did not go through says so", async () => {
  opened.mockImplementationOnce(async () => {
    throw new Error("refused");
  });
  show();
  await page.getByRole("button", { name: "Open anyway" }).click();
  await expect.element(page.getByRole("alert")).toHaveTextContent("Couldn’t do that. Try again.");
});

test("the lists' own refusal keeps its own page", async () => {
  show({ ...NOT_PRIVATE, url: "https://scam.example/", blocked: "badware" });
  expect(page.getByRole("region", { name: "This page is not private" }).query()).toBeNull();
  await expect.element(page.getByRole("button", { name: "Continue anyway" })).toBeVisible();
});
