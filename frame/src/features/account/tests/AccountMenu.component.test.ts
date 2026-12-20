import { expect, test, vi } from "vitest";
import { page } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import type { ProfileEntryView, ProfilesView } from "$shared/ipc/bindings";
import AccountMenuStage from "./AccountMenuStage.svelte";

const native = vi.hoisted(() => ({
  profiles: null as unknown as ProfilesView,
  command: vi.fn(async (_id: string) => ({ operation_id: "op", accepted: true })),
  switch: vi.fn(async (_id: string) => ({ status: "ok", data: null })),
}));

vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings({
    profilesGet: vi.fn(async () => ({ status: "ok" as const, data: native.profiles })),
    profilesSwitch: native.switch as never,
    runCommand: native.command as never,
  });
});

vi.mock("$domain/keymap", () => ({
  keymap: { all: () => [{ id: "browser.settings", accelerator: "CmdOrCtrl+," }] },
}));

const ID = (n: number) => `01J${String(n).padStart(23, "0")}`;
const entry = (n: number, name: string, color: number): ProfileEntryView => ({
  id: ID(n),
  name,
  kind: n === 1 ? "default" : "named",
  avatar: { style: "initials", color, symbol: 0, revision: 1 },
});
const solo = [entry(1, "Ada Lovelace", 1)];
const three = [solo[0]!, entry(2, "Work", 4), entry(3, "Side Project", 8)];

const shots = "../../../../../target/look/account-menu";
const settle = (ms = 500) => new Promise((done) => setTimeout(done, ms));

async function shoot(name: string) {
  for (const theme of ["dark", "light"]) {
    document.documentElement.dataset.theme = theme;
    await settle();
    await page.screenshot({ path: `${shots}/${name}-${theme}.png` });
  }
  document.documentElement.dataset.theme = "dark";
}

async function open(profiles: ProfileEntryView[], name = "Account") {
  native.profiles = { current: ID(1), private: false, profiles };
  const screen = await render(AccountMenuStage);
  await settle(200);
  await screen.getByRole("button", { name, exact: true }).click();
  await expect.element(page.getByRole("menuitem", { name: /^Settings/u })).toBeVisible();
  await expect.poll(() => document.querySelector<HTMLElement>(".work-menu")?.inert).toBe(false);
  return screen;
}

test("the menu leads with who you are, then models and settings", async () => {
  await page.viewport(520, 420);
  native.command.mockClear();
  const screen = await open(three);

  const items = page.getByRole("menuitem").all();
  expect(
    items.map(
      (item) => item.element().getAttribute("aria-label") ?? item.element().textContent?.trim(),
    ),
  ).toEqual([
    "Ada Lovelace — Profile Settings",
    "Switch to Work",
    "Switch to Side Project",
    "Models",
    expect.stringContaining("Settings"),
  ]);
  expect(page.getByRole("menuitem", { name: /^Account/u }).query()).toBeNull();
  expect(page.getByRole("menuitem", { name: /Sign in/u }).query()).toBeNull();
  expect(page.getByText("History").query()).toBeNull();
  expect(page.getByText("Downloads").query()).toBeNull();

  await page.getByRole("menuitem", { name: /Profile Settings/u }).click();
  expect(native.command).toHaveBeenLastCalledWith("settings.profiles");
  await screen.getByRole("button", { name: "Account", exact: true }).click();
  await page.getByRole("menuitem", { name: "Models" }).click();
  expect(native.command).toHaveBeenLastCalledWith("settings.ai");
  await screen.getByRole("button", { name: "Account", exact: true }).click();
  await page.getByRole("menuitem", { name: /^Settings/u }).click();
  expect(native.command).toHaveBeenLastCalledWith("browser.settings");
});

test("another profile is one click away", async () => {
  await page.viewport(520, 420);
  native.switch.mockClear();
  await open(three);
  await page.getByRole("menuitem", { name: "Switch to Side Project" }).click();
  expect(native.switch).toHaveBeenCalledWith(ID(3));
});

test("a lone profile has no one to switch to", async () => {
  await page.viewport(520, 420);
  await open(solo);
  expect(page.getByRole("menuitem", { name: /Switch to/u }).query()).toBeNull();
  await expect.element(page.getByRole("menuitem", { name: "Models" })).toBeVisible();
});

test("the menu is part of the keyboard", async () => {
  await page.viewport(520, 420);
  native.command.mockClear();
  const screen = await open(solo);
  await expect.element(page.getByRole("menuitem", { name: /Profile Settings/u })).toHaveFocus();
  await expect
    .element(page.getByRole("button", { name: "Account", exact: true }))
    .toHaveAttribute("aria-expanded", "true");
  await page.getByRole("menuitem", { name: /Profile Settings/u }).click();
  await screen.getByRole("button", { name: "Account", exact: true }).click();
  const { userEvent } = await import("vitest/browser");
  await userEvent.keyboard("{Escape}");
  await expect
    .element(page.getByRole("button", { name: "Account", exact: true }))
    .toHaveAttribute("aria-expanded", "false");
});

test("what the menu looks like, with one profile and three", { timeout: 90_000 }, async () => {
  await page.viewport(520, 420);
  for (const [name, profiles] of [
    ["three", three],
    ["one", solo],
  ] as const) {
    const screen = await open([...profiles]);
    await shoot(name);
    await screen.unmount();
  }
});
