import { afterEach, expect, test, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import type { Settlement } from "$domain/operations";
import type { RoomProtectionRowView } from "$shared/ipc/bindings";
import { pressShiftTab, pressTab } from "$shared/testing/keyboard";
import RoomPrivacy from "../components/RoomPrivacy.svelte";

const native = vi.hoisted(() => ({
  protect: vi.fn<typeof import("$domain/tabs").tabs.setSpaceProtection>(),
  reload: vi.fn<typeof import("$domain/tabs").tabs.reloadSpacePages>(),
}));
vi.mock("$domain/tabs", () => ({
  tabs: {
    setSpaceProtection: native.protect,
    reloadSpacePages: native.reload,
  },
}));

const applied: Settlement = { outcome: "applied", disposition: null };
const refused: Settlement = { outcome: "rejected", disposition: null };

const REASON = "Strict turns this on. To choose, turn Strict off.";
const NAMES = [
  "Round page size",
  "Strict",
  "Remove tracking codes",
  "Block cookie banners",
  "Warn before pages without https",
];

function rows(overrides: Partial<Record<string, Partial<RoomProtectionRowView>>> = {}) {
  return (
    ["round_page_size", "strict", "tracking_codes", "cookie_banners", "https_warning"] as const
  ).map((option): RoomProtectionRowView => ({
    option,
    choice: "inherit",
    app_default: false,
    on: false,
    forced_by_strict: false,
    ...overrides[option],
  }));
}

/** A strict room: the three rows strict covers are on and locked. */
const strictRows = () =>
  rows({
    strict: { choice: "on", on: true },
    tracking_codes: { on: true, forced_by_strict: true },
    cookie_banners: { choice: "off", on: true, forced_by_strict: true },
    https_warning: { on: true, forced_by_strict: true },
  });

const optionsOf = (name: string) =>
  [...page.getByRole("combobox", { name }).element().querySelectorAll("option")].map(
    (option) => option.text,
  );

afterEach(() => {
  native.protect.mockReset();
  native.reload.mockReset();
});

test("each option is a named picker that starts on the app setting and names it", async () => {
  await render(RoomPrivacy, {
    space: "bank",
    rows: rows({ cookie_banners: { app_default: true, on: true } }),
    pages: 2,
  });
  await expect.element(page.getByRole("group", { name: "Privacy" })).toBeVisible();
  for (const name of NAMES) {
    const picker = page.getByRole("combobox", { name });
    await expect.element(picker).toBeEnabled();
    await expect.element(picker).toHaveValue("inherit");
  }
  expect(optionsOf("Strict")).toEqual(["Use app setting (Off)", "On", "Off"]);
  expect(optionsOf("Block cookie banners")).toEqual(["Use app setting (On)", "On", "Off"]);
  expect(page.getByText(REASON).query()).toBeNull();
  expect(page.getByText("Applies as pages load.").query()).toBeNull();
});

test("a strict room shows the rows it covers as on, locked, with the reason", async () => {
  await render(RoomPrivacy, { space: "bank", rows: strictRows(), pages: 1 });
  await expect.element(page.getByRole("combobox", { name: "Strict" })).toHaveValue("on");
  await expect.element(page.getByRole("combobox", { name: "Round page size" })).toBeEnabled();
  for (const name of [
    "Remove tracking codes",
    "Block cookie banners",
    "Warn before pages without https",
  ]) {
    const picker = page.getByRole("combobox", { name });
    await expect.element(picker).toBeDisabled();
    await expect.element(picker).toHaveAccessibleDescription(REASON);
    expect(optionsOf(name)).toEqual(["On (strict)"]);
  }
  await expect.element(page.getByText(REASON)).toBeVisible();
});

test("the keyboard reaches each enabled picker in order and skips the locked ones", async () => {
  await render(RoomPrivacy, { space: "bank", rows: strictRows(), pages: 1 });
  await pressTab();
  await expect.element(page.getByRole("combobox", { name: "Round page size" })).toHaveFocus();
  await pressTab();
  await expect.element(page.getByRole("combobox", { name: "Strict" })).toHaveFocus();
  await pressShiftTab();
  await expect.element(page.getByRole("combobox", { name: "Round page size" })).toHaveFocus();
});

test("a choice sends that option alone, then offers to reload only this room", async () => {
  native.protect.mockResolvedValue(applied);
  native.reload.mockResolvedValue(applied);
  await render(RoomPrivacy, { space: "bank", rows: rows(), pages: 3 });
  await page.getByRole("combobox", { name: "Round page size" }).selectOptions("On");
  await expect.poll(() => native.protect.mock.calls).toEqual([["bank", "round_page_size", "on"]]);
  await expect.element(page.getByRole("status").getByText("Applies as pages load.")).toBeVisible();
  const again = page.getByRole("button", { name: "Reload this room's pages" });
  await again.click();
  expect(native.reload).toHaveBeenCalledExactlyOnceWith("bank");
  await expect.element(again).not.toBeInTheDocument();
});

test("a room with no tabs says when it applies and offers no reload", async () => {
  native.protect.mockResolvedValue(applied);
  await render(RoomPrivacy, { space: "bank", rows: rows(), pages: 0 });
  await page.getByRole("combobox", { name: "Strict" }).selectOptions("On");
  await expect.element(page.getByText("Applies as pages load.")).toBeVisible();
  expect(page.getByRole("button", { name: "Reload this room's pages" }).query()).toBeNull();
});

test("a refused choice says so and the picker goes back to what native holds", async () => {
  native.protect.mockResolvedValue(refused);
  await render(RoomPrivacy, { space: "bank", rows: rows(), pages: 1 });
  const strict = page.getByRole("combobox", { name: "Strict" });
  await strict.selectOptions("Off");
  await expect.element(page.getByRole("alert")).toHaveTextContent("That did not work. Try again.");
  await expect.element(strict).toHaveValue("inherit");
  expect(page.getByText("Applies as pages load.").query()).toBeNull();
});

test("a choice made with the keyboard alone is sent", async () => {
  native.protect.mockResolvedValue(applied);
  await render(RoomPrivacy, { space: "bank", rows: rows(), pages: 1 });
  await pressTab();
  const size = page.getByRole("combobox", { name: "Round page size" });
  await expect.element(size).toHaveFocus();
  await userEvent.selectOptions(size, "Off");
  await expect.poll(() => native.protect.mock.lastCall).toEqual(["bank", "round_page_size", "off"]);
});
