import { afterEach, expect, test, vi } from "vitest";
import { userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import { flushSync } from "svelte";
import type { StoreAskView } from "$shared/ipc/bindings";

const native = vi.hoisted(() => ({
  ask: null as StoreAskView | null,
  answer: vi.fn(),
  modal: vi.fn(),
}));
vi.mock("$domain/tabs", async () => {
  const { tabsMock } = await import("./store-ask-state.svelte");
  return { tabs: tabsMock(native) };
});
vi.mock("$domain/surface", () => ({
  holdChromeModal: () => {
    native.modal(true);
    return () => native.modal(false);
  },
}));

import StoreAskDialog from "../components/StoreAskDialog.svelte";
import { setAsk } from "./store-ask-state.svelte";

const MOVE: StoreAskView = {
  ask: "7",
  kind: "move",
  tab: "tab-1",
  space: "work",
  space_name: "Work",
};

async function asked(question: StoreAskView = MOVE) {
  const row = document.createElement("button");
  row.dataset.zephiumTabId = "tab-1";
  row.textContent = "Tab";
  document.body.append(row);
  row.focus();
  const screen = await render(StoreAskDialog);
  flushSync(() => setAsk(question));
  return { screen, row };
}

afterEach(() => {
  setAsk(null);
  native.answer.mockReset();
  native.modal.mockReset();
  document.querySelectorAll("[data-zephium-tab-id]").forEach((row) => row.remove());
});

test("a move to other sign-ins asks first, with focus on Cancel", async () => {
  native.answer.mockResolvedValue({ outcome: "no_op", disposition: null });
  const { screen } = await asked();
  const dialog = screen.getByRole("alertdialog", { name: "Move to Work?" });
  await expect.element(dialog).toBeVisible();
  await expect
    .element(dialog)
    .toHaveAccessibleDescription(
      "It uses other sign-ins. The page reloads and you may be signed out there.",
    );
  await expect.element(screen.getByRole("button", { name: "Cancel" })).toHaveFocus();
  // Pages leave the screen while it is open, or they would cover it.
  expect(native.modal).toHaveBeenCalledWith(true);
});

test("Escape cancels and focus returns to the tab", async () => {
  native.answer.mockImplementation(async () => {
    setAsk(null);
    return { outcome: "no_op", disposition: null };
  });
  const { screen, row } = await asked();
  await expect.element(screen.getByRole("button", { name: "Cancel" })).toHaveFocus();
  await userEvent.keyboard("{Escape}");
  await expect.poll(() => native.answer.mock.calls).toEqual([["7", false]]);
  await expect.poll(() => document.activeElement).toBe(row);
  expect(screen.getByRole("alertdialog").query()).toBeNull();
});

test("Move answers yes once", async () => {
  native.answer.mockImplementation(async () => {
    setAsk(null);
    return { outcome: "applied", disposition: null };
  });
  const { screen } = await asked();
  await userEvent.keyboard("{Tab}");
  await expect.element(screen.getByRole("button", { name: "Move" })).toHaveFocus();
  await userEvent.keyboard("{Enter}");
  await expect.poll(() => native.answer.mock.calls).toEqual([["7", true]]);
});

test("other sign-ins for a whole space name what reloads", async () => {
  const { screen } = await asked({ ...MOVE, kind: "change", tab: null });
  const dialog = screen.getByRole("alertdialog", { name: "Use other sign-ins in Work?" });
  await expect
    .element(dialog)
    .toHaveAccessibleDescription("Its open pages reload and you may be signed out there.");
  await expect.element(screen.getByRole("button", { name: "Change" })).toBeVisible();
});
