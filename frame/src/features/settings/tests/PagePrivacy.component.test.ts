import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page } from "vitest/browser";
import { pressTab } from "$shared/testing/keyboard";
import PagePrivacy from "../components/PagePrivacy.svelte";

const GPC_NAME = "Tell sites not to sell or share my data (Global Privacy Control)";
const CODES_NAME = "Remove tracking codes from links";
const COPY_NAME = "Copy links without tracking codes";

const native = vi.hoisted(() => ({
  values: new Map<string, string>(),
  saving: false,
  set: vi.fn(),
  rooms: true,
}));
vi.mock("$domain/tabs", () => ({
  tabs: { protectionAvailable: () => native.rooms },
}));
// The stored defaults: the signal on, code removal off.
const DEFAULTS: Record<string, string> = {
  "privacy.global-privacy-control": "true",
  "privacy.remove-tracking-codes": "false",
};
// Copying without codes is left out: it is on unless saved as "false".
vi.mock("$domain/preferences", () => ({
  preferences: {
    value: (key: string) => native.values.get(key) ?? DEFAULTS[key] ?? "",
    saving: () => native.saving,
    set: native.set,
  },
}));
beforeEach(() => {
  native.values.clear();
  native.saving = false;
  native.rooms = true;
});
afterEach(() => vi.clearAllMocks());

test("both choices are named switches under a named group: the signal on, code removal off", async () => {
  const screen = await render(PagePrivacy);
  await expect.element(page.getByRole("heading", { name: "Tracking", exact: true })).toBeVisible();
  const gpc = page.getByRole("switch", { name: GPC_NAME });
  const codes = page.getByRole("switch", { name: CODES_NAME });
  await expect.element(gpc).toBeChecked();
  await expect.element(codes).not.toBeChecked();
  expect(screen.container.textContent).toContain("Needs macOS 27 or later");
  expect(screen.container.textContent).toContain("Off until you turn it on.");
  expect(screen.container.textContent).toContain("Sites where you paused protection keep them");
});

test("a switch writes only its own choice", async () => {
  await render(PagePrivacy);
  await page.getByRole("switch", { name: CODES_NAME }).click();
  expect(native.set).toHaveBeenCalledExactlyOnceWith("privacy.remove-tracking-codes", "true");
});

test("code removal is on only when saved as on", async () => {
  native.values.set("privacy.remove-tracking-codes", "true");
  await render(PagePrivacy);
  const codes = page.getByRole("switch", { name: CODES_NAME });
  await expect.element(codes).toBeChecked();
  await codes.click();
  expect(native.set).toHaveBeenCalledExactlyOnceWith("privacy.remove-tracking-codes", "false");
});

test("a choice turned off shows off and can be turned back on", async () => {
  native.values.set("privacy.global-privacy-control", "false");
  await render(PagePrivacy);
  const gpc = page.getByRole("switch", { name: GPC_NAME });
  await expect.element(gpc).not.toBeChecked();
  await expect.element(page.getByRole("switch", { name: CODES_NAME })).not.toBeChecked();
  await gpc.click();
  expect(native.set).toHaveBeenCalledExactlyOnceWith("privacy.global-privacy-control", "true");
});

test("the keyboard reaches both switches in order and Space toggles one", async () => {
  await render(PagePrivacy);
  const gpc = page.getByRole("switch", { name: GPC_NAME });
  const codes = page.getByRole("switch", { name: CODES_NAME });
  await pressTab();
  await expect.element(gpc).toHaveFocus();
  await pressTab();
  await expect.element(codes).toHaveFocus();
  const { userEvent } = await import("vitest/browser");
  await userEvent.keyboard(" ");
  expect(native.set).toHaveBeenCalledWith("privacy.remove-tracking-codes", "true");
});

test("the switches wait while a choice is being saved", async () => {
  native.saving = true;
  await render(PagePrivacy);
  await expect.element(page.getByRole("switch", { name: GPC_NAME })).toBeDisabled();
  await expect.element(page.getByRole("switch", { name: CODES_NAME })).toBeDisabled();
  await expect.element(page.getByRole("switch", { name: COPY_NAME })).toBeDisabled();
});

test("copying without tracking codes is on by default and says how to keep them", async () => {
  const screen = await render(PagePrivacy);
  const copy = page.getByRole("switch", { name: COPY_NAME });
  await expect.element(copy).toBeChecked();
  expect(screen.container.textContent).toContain("On until you turn it off.");
  expect(screen.container.textContent).toContain("Copy Link with Tracking Codes keeps them.");
  await copy.click();
  expect(native.set).toHaveBeenCalledExactlyOnceWith("privacy.copy-clean-links", "false");
});

test("copying without tracking codes shows off only when saved as off", async () => {
  native.values.set("privacy.copy-clean-links", "false");
  await render(PagePrivacy);
  const copy = page.getByRole("switch", { name: COPY_NAME });
  await expect.element(copy).not.toBeChecked();
  await copy.click();
  expect(native.set).toHaveBeenCalledExactlyOnceWith("privacy.copy-clean-links", "true");
});

test("the keyboard reaches the copy switch after code removal", async () => {
  await render(PagePrivacy);
  await pressTab();
  await pressTab();
  await expect.element(page.getByRole("switch", { name: CODES_NAME })).toHaveFocus();
  await pressTab();
  await expect.element(page.getByRole("switch", { name: COPY_NAME })).toHaveFocus();
  const { userEvent } = await import("vitest/browser");
  await userEvent.keyboard(" ");
  expect(native.set).toHaveBeenCalledWith("privacy.copy-clean-links", "false");
});

const ROOM_DEFAULTS = [
  ["Block cookie banners", "privacy.block-cookie-banners"],
  ["Round the page size", "privacy.round-page-size"],
  ["Strict rooms", "privacy.strict"],
  ["Warn before pages without https", "privacy.https-warning"],
] as const;

test("the room defaults are named switches, off until turned on, each writing its own key", async () => {
  const screen = await render(PagePrivacy);
  for (const [name, key] of ROOM_DEFAULTS) {
    const toggle = page.getByRole("switch", { name });
    await expect.element(toggle).not.toBeChecked();
    await toggle.click();
    expect(native.set).toHaveBeenLastCalledWith(key, "true");
  }
  expect(native.set).toHaveBeenCalledTimes(ROOM_DEFAULTS.length);
  expect(screen.container.textContent).toContain("Each room can choose for itself.");
});

test("a room default saved as on shows on", async () => {
  native.values.set("privacy.strict", "true");
  await render(PagePrivacy);
  await expect.element(page.getByRole("switch", { name: "Strict rooms" })).toBeChecked();
  await expect.element(page.getByRole("switch", { name: "Round the page size" })).not.toBeChecked();
});

test("the keyboard reaches the room defaults after the tracking switches", async () => {
  await render(PagePrivacy);
  for (const name of [
    GPC_NAME,
    CODES_NAME,
    "Copy links without tracking codes",
    ...ROOM_DEFAULTS.map(([label]) => label),
  ]) {
    await pressTab();
    await expect.element(page.getByRole("switch", { name })).toHaveFocus();
  }
});

test("a platform without room protection offers no room defaults", async () => {
  native.rooms = false;
  await render(PagePrivacy);
  await expect.element(page.getByRole("switch", { name: CODES_NAME })).toBeVisible();
  for (const [name] of ROOM_DEFAULTS) {
    expect(page.getByRole("switch", { name }).query()).toBeNull();
  }
});

const FRAUD_NAME = "Warn about fraudulent websites";
const FRAUD = "privacy.fraudulent-website-warning";

test("the fraudulent-website warning is a named switch under its own group, on until turned off", async () => {
  const screen = await render(PagePrivacy);
  await expect
    .element(page.getByRole("heading", { name: "Safe browsing", exact: true }))
    .toBeVisible();
  const warn = page.getByRole("switch", { name: FRAUD_NAME });
  await expect.element(warn).toBeChecked();
  // The help says what Apple and Google receive, and what they do not.
  expect(screen.container.textContent).toContain(
    "it may send Apple and Google a code made from the page's address, not the address itself.",
  );
  expect(screen.container.textContent).toContain("Google may see your IP address.");
  await warn.click();
  expect(native.set).toHaveBeenCalledExactlyOnceWith(FRAUD, "false");
});

test("the fraudulent-website warning shows off only when saved as off", async () => {
  native.values.set(FRAUD, "false");
  await render(PagePrivacy);
  const warn = page.getByRole("switch", { name: FRAUD_NAME });
  await expect.element(warn).not.toBeChecked();
  await warn.click();
  expect(native.set).toHaveBeenCalledExactlyOnceWith(FRAUD, "true");
});

test("the keyboard reaches the fraudulent-website warning last and Space turns it off", async () => {
  await render(PagePrivacy);
  for (const name of [
    GPC_NAME,
    CODES_NAME,
    COPY_NAME,
    ...ROOM_DEFAULTS.map(([label]) => label),
    FRAUD_NAME,
  ]) {
    await pressTab();
    await expect.element(page.getByRole("switch", { name })).toHaveFocus();
  }
  const { userEvent } = await import("vitest/browser");
  await userEvent.keyboard(" ");
  expect(native.set).toHaveBeenCalledExactlyOnceWith(FRAUD, "false");
});

test("the fraudulent-website warning waits while a choice is being saved", async () => {
  native.saving = true;
  await render(PagePrivacy);
  await expect.element(page.getByRole("switch", { name: FRAUD_NAME })).toBeDisabled();
});
