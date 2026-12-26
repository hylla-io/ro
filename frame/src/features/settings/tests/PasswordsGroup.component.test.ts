import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page } from "vitest/browser";
import { pressTab } from "$shared/testing/keyboard";
import PasswordsGroup from "../components/PasswordsGroup.svelte";

const NAME = "Go to the password after the user name";

const native = vi.hoisted(() => ({
  values: new Map<string, string>(),
  saving: false,
  set: vi.fn(),
}));
// Left out of the stored values: the helper is on unless saved as "false".
vi.mock("$domain/preferences", () => ({
  preferences: {
    value: (key: string) => native.values.get(key) ?? "",
    saving: () => native.saving,
    set: native.set,
  },
}));
beforeEach(() => {
  native.values.clear();
  native.saving = false;
});
afterEach(() => vi.clearAllMocks());

test("the helper is a named switch, on by default, under a group that says who fills", async () => {
  const screen = await render(PasswordsGroup);
  await expect.element(page.getByRole("heading", { name: "Passwords", exact: true })).toBeVisible();
  const next = page.getByRole("switch", { name: NAME });
  await expect.element(next).toBeChecked();
  const text = screen.container.textContent;
  expect(text).toContain(
    "Your Mac fills them in. ro never sees or keeps a password filled this way.",
  );
  expect(text).toContain("On until you turn it off.");
  expect(text).toContain("It never sends the form.");
  expect(text).toContain("Press Escape to close Passwords.");
  expect(text).toContain("Needs macOS 27 or later.");
  await next.click();
  expect(native.set).toHaveBeenCalledExactlyOnceWith("passwords.next-field", "false");
});

test("the helper shows off only when saved as off, and turns back on", async () => {
  native.values.set("passwords.next-field", "false");
  await render(PasswordsGroup);
  const next = page.getByRole("switch", { name: NAME });
  await expect.element(next).not.toBeChecked();
  await next.click();
  expect(native.set).toHaveBeenCalledExactlyOnceWith("passwords.next-field", "true");
});

test("the switch waits while a choice is being saved", async () => {
  native.saving = true;
  await render(PasswordsGroup);
  await expect.element(page.getByRole("switch", { name: NAME })).toBeDisabled();
});

test("the keyboard reaches the switch and Space turns it off", async () => {
  await render(PasswordsGroup);
  await pressTab();
  await expect.element(page.getByRole("switch", { name: NAME })).toHaveFocus();
  const { userEvent } = await import("vitest/browser");
  await userEvent.keyboard(" ");
  expect(native.set).toHaveBeenCalledWith("passwords.next-field", "false");
});
