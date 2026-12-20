import { expect, test, vi } from "vitest";
import { page } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import { flushSync } from "svelte";
import "$styles/global.css";
import SettingsNavigation from "../components/SettingsNavigation.svelte";

const catalog = vi.hoisted(() => ({ loaded: false }));
vi.mock("../lib/catalog", async (original) => {
  catalog.loaded = true;
  return original<typeof import("../lib/catalog")>();
});

const native = vi.hoisted(() => ({
  runCommand: vi.fn(async () => ({ accepted: true, operation_id: null })),
}));
vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings({
    runCommand: native.runCommand,
  });
});

test("the current page's plate travels to the page chosen next", async () => {
  await page.viewport(400, 900);
  const screen = await render(SettingsNavigation);
  const items = [...screen.container.querySelectorAll<HTMLElement>(".settings-nav-item")];
  const current = items.find((item) => item.getAttribute("aria-current") === "page")!;
  const next = items.at(-1)!;
  expect(next).not.toBe(current);

  next.click();
  flushSync();
  const glides = screen.container.querySelectorAll<HTMLElement>(".selection-glide");
  expect(glides).toHaveLength(1);
  expect(next.getAttribute("aria-current")).toBe("page");
  expect(next.hasAttribute("data-gliding")).toBe(true);
  await expect.poll(() => glides[0]!.isConnected, { timeout: 2000 }).toBe(false);
  expect(next.hasAttribute("data-gliding")).toBe(false);
});

test("the browser can show the settings column without loading the field catalog", async () => {
  const screen = await render(SettingsNavigation);
  await expect.element(screen.getByRole("navigation", { name: "Settings" })).toBeVisible();
  expect(catalog.loaded).toBe(false);
  await screen.unmount();
});

test("the column groups its pages as Browser, Work and App", async () => {
  await page.viewport(400, 900);
  const screen = await render(SettingsNavigation);
  await expect.element(screen.getByRole("navigation", { name: "Settings" })).toBeVisible();
  const groups = [...screen.container.querySelectorAll(".settings-nav-group h2")].map(
    (heading) => heading.textContent,
  );
  expect(groups).toEqual(["Browser", "Work", "App"]);
  expect(screen.container.textContent).not.toContain("Plugins");
  await screen.unmount();
});

test("Extensions opens the extension manager instead of a settings section", async () => {
  await page.viewport(400, 900);
  const screen = await render(SettingsNavigation);
  const button = screen.getByRole("button", { name: "Extensions" });
  await expect.element(button).toBeVisible();
  await button.click();
  expect(native.runCommand).toHaveBeenCalledExactlyOnceWith("browser.extensions");
  expect(screen.container.querySelector('[aria-current="page"]')).not.toBe(button.element());
  await screen.unmount();
});
