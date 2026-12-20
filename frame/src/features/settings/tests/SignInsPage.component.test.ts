import { afterEach, expect, test, vi } from "vitest";
import { userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import type { LoginSetView } from "$shared/ipc/bindings";

const native = vi.hoisted(() => ({
  sets: [] as LoginSetView[],
  rename: vi.fn(),
  remove: vi.fn(),
  clear: vi.fn(),
  notice: vi.fn(),
}));
vi.mock("$domain/tabs", () => ({
  tabs: {
    loginSets: () => native.sets,
    renameLoginSet: native.rename,
    deleteLoginSet: native.remove,
    clearLoginSet: native.clear,
  },
}));
vi.mock("$domain/surface", () => ({ holdChromeModal: () => () => {} }));
vi.mock("$session/notice.svelte", () => ({ show: native.notice }));

import SignInsPage from "../components/sections/SignInsPage.svelte";

const applied = { outcome: "applied", disposition: null };

afterEach(() => {
  native.sets = [];
  for (const fn of [native.rename, native.remove, native.clear, native.notice]) fn.mockReset();
});

test("with no sets it says how to make one", async () => {
  const screen = await render(SignInsPage);
  await expect
    .element(screen.getByText(/To make one, edit a space and choose New sign-ins/))
    .toBeVisible();
});

test("a set in use cannot be deleted, and the text names its spaces", async () => {
  native.sets = [{ id: "work", name: "Work", spaces: ["Office", "Team"] }];
  const screen = await render(SignInsPage);
  const remove = screen.getByRole("button", { name: "Delete Work" });
  await expect.element(remove).toBeDisabled();
  await expect
    .element(remove)
    .toHaveAccessibleDescription("To delete it, choose other sign-ins for Office and Team first.");
  await expect.element(screen.getByText("Used by Office and Team.")).toBeVisible();
});

test("deleting an unused set confirms first, Cancel first in line", async () => {
  native.sets = [{ id: "work", name: "Work", spaces: [] }];
  native.remove.mockResolvedValue(applied);
  const screen = await render(SignInsPage);
  await screen.getByRole("button", { name: "Delete Work" }).click();
  const dialog = screen.getByRole("dialog", { name: "Sign out of these sites?" });
  await expect.element(dialog).toHaveAccessibleDescription("These sign-ins will be removed.");
  await expect.element(screen.getByRole("button", { name: "Cancel" })).toHaveFocus();
  await userEvent.keyboard("{Escape}");
  await expect.element(dialog).not.toBeInTheDocument();
  expect(native.remove).not.toHaveBeenCalled();

  await screen.getByRole("button", { name: "Delete Work" }).click();
  await screen.getByRole("button", { name: "Delete", exact: true }).click();
  await expect.poll(() => native.remove.mock.calls).toEqual([["work"]]);
  await expect.element(screen.getByRole("status")).toHaveTextContent("Work was deleted.");
});

test("clearing signs one set out and says so", async () => {
  native.sets = [{ id: "work", name: "Work", spaces: ["Office"] }];
  native.clear.mockResolvedValue({ kind: "cleared" });
  const screen = await render(SignInsPage);
  await screen.getByRole("button", { name: "Clear sign-ins of Work" }).click();
  await expect
    .element(screen.getByRole("dialog", { name: "Sign out of every site in Work?" }))
    .toBeVisible();
  await screen.getByRole("button", { name: "Clear Sign-ins", exact: true }).click();
  await expect.poll(() => native.clear.mock.calls).toEqual([["work"]]);
  await expect
    .poll(() => native.notice.mock.calls[0]?.[0])
    .toBe("Signed out of every site in Work.");
});

test("renaming works by keyboard and Escape keeps the name", async () => {
  native.sets = [{ id: "work", name: "Work", spaces: [] }];
  native.rename.mockResolvedValue(applied);
  const screen = await render(SignInsPage);
  const rename = screen.getByRole("button", { name: "Rename Work" });
  await rename.click();
  const field = screen.getByRole("textbox", { name: "New name for Work" });
  await expect.element(field).toHaveFocus();
  await userEvent.keyboard("{Escape}");
  await expect.element(rename).toHaveFocus();
  expect(native.rename).not.toHaveBeenCalled();

  await rename.click();
  await screen.getByRole("textbox", { name: "New name for Work" }).fill("Office");
  await userEvent.keyboard("{Enter}");
  await expect.poll(() => native.rename.mock.calls).toEqual([["work", "Office"]]);
});
