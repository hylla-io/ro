import { afterEach, expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
import "$styles/global.css";
import UpdateChecksPrompt from "../components/UpdateChecksPrompt.svelte";
import { pressTab } from "$shared/testing/keyboard";

const actions = vi.hoisted(() => ({
  settleUpdateAsk: vi.fn(),
  set: vi.fn(async () => {}),
}));

vi.mock("$domain/webext", async (importOriginal) => ({
  webext: { settleUpdateAsk: actions.settleUpdateAsk },
  updateChecks: (await importOriginal<typeof import("$domain/webext")>()).updateChecks,
}));
vi.mock("$domain/preferences", () => ({ preferences: { set: actions.set } }));
vi.mock("$session/sidebar-mode.svelte", () => ({
  COMPACT_WIDTH: 48,
  effectiveWidth: () => 320,
  expandBriefly: () => () => {},
  hasPanel: () => false,
}));

afterEach(() => vi.clearAllMocks());

const dialog = () =>
  page.getByRole("alertdialog", { name: "Check Google for updates to your extensions?" });
const notNow = () => page.getByRole("button", { name: "Not now", exact: true });
const allow = () => page.getByRole("button", { name: "Allow", exact: true });

test("asks by name, says what would be sent, and rests on the quiet answer", async () => {
  render(UpdateChecksPrompt);
  await expect.element(dialog()).toBeVisible();
  await expect
    .element(dialog())
    .toHaveAccessibleDescription(
      "ro would send the ids of your installed extensions to Google every few hours. Without this, extensions update only when you do it yourself.",
    );
  await expect.element(notNow()).toHaveFocus();
  expect(actions.set).not.toHaveBeenCalled();
});

test("Allow is reached and chosen with the keyboard alone", async () => {
  render(UpdateChecksPrompt);
  await expect.element(notNow()).toHaveFocus();
  await pressTab();
  await expect.element(allow()).toHaveFocus();
  await userEvent.keyboard("{Enter}");
  expect(actions.set).toHaveBeenCalledExactlyOnceWith("extensions.update-checks", "allowed");
  expect(actions.settleUpdateAsk).toHaveBeenCalledOnce();
});

test("Enter on arrival answers Not now, which is kept so the question is asked once", async () => {
  render(UpdateChecksPrompt);
  await expect.element(notNow()).toHaveFocus();
  await userEvent.keyboard("{Enter}");
  expect(actions.set).toHaveBeenCalledExactlyOnceWith("extensions.update-checks", "refused");
  expect(actions.settleUpdateAsk).toHaveBeenCalledOnce();
});

test("Escape is Not now", async () => {
  render(UpdateChecksPrompt);
  await expect.element(dialog()).toBeVisible();
  await userEvent.keyboard("{Escape}");
  expect(actions.set).toHaveBeenCalledExactlyOnceWith("extensions.update-checks", "refused");
  expect(actions.settleUpdateAsk).toHaveBeenCalledOnce();
});
