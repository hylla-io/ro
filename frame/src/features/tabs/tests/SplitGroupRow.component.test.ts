import { expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { userEvent } from "vitest/browser";
import { tabFixture } from "$shared/testing/fixtures";
import SplitGroupRow from "../components/SplitGroupRow.svelte";

function props(onExit = vi.fn(), onClose = vi.fn()) {
  return {
    tabs: [tabFixture({ id: "a", title: "Tab a" }), tabFixture({ id: "b", title: "Tab b" })],
    activeId: "a",
    splitting: false,
    onSelect: vi.fn(),
    onClose,
    onExit,
    onContextMenu: vi.fn(),
    onPointerDown: vi.fn(),
    onPointerMove: vi.fn(),
    onPointerUp: vi.fn(),
    onPointerCancel: vi.fn(),
  };
}

test("a split group shows a named exit that ends the split and closes no tab", async () => {
  const onExit = vi.fn();
  const onClose = vi.fn();
  const screen = await render(SplitGroupRow, props(onExit, onClose));
  const exit = screen.getByRole("button", { name: "Exit split view", exact: true });
  // Shown without hover or focus: the way out is never hidden.
  await expect.element(exit).toBeVisible();
  const box = (exit.element() as HTMLElement).getBoundingClientRect();
  expect(box.width).toBeGreaterThanOrEqual(24);
  expect(box.height).toBeGreaterThanOrEqual(24);
  expect(getComputedStyle(exit.element()).opacity).toBe("1");
  await exit.click();
  expect(onExit).toHaveBeenCalledOnce();
  expect(onClose).not.toHaveBeenCalled();
});

test("the exit is reached by keyboard and the group is named by its head", async () => {
  const onExit = vi.fn();
  const screen = await render(SplitGroupRow, props(onExit));
  await expect.element(screen.getByRole("list", { name: "Split view" })).toBeVisible();
  const exit = screen.getByRole("button", { name: "Exit split view", exact: true });
  (exit.element() as HTMLElement).focus();
  expect(document.activeElement).toBe(exit.element());
  await userEvent.keyboard("{Enter}");
  expect(onExit).toHaveBeenCalledOnce();
});
