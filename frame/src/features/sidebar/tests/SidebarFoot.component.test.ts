import { expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import "$styles/global.css";
import * as notices from "$session/notice.svelte";
import PrivateReturn from "../components/PrivateReturn.svelte";
import SidebarNotice from "../components/SidebarNotice.svelte";

vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings({});
});
vi.mock("$domain/profiles", () => ({
  profiles: { retain: () => {}, release: () => {}, privateAside: () => true, privateTabs: () => 2 },
}));

// The window already holds the chrome off its own edge, so a card that adds a
// margin of its own looks inset twice.
function flush(card: Element, column: Element) {
  const edges = card.getBoundingClientRect();
  const box = column.getBoundingClientRect();
  expect(edges.left).toBe(box.left);
  expect(edges.right).toBe(box.right);
}

test("a notice sits flush with the column's edges", async () => {
  const screen = await render(SidebarNotice);
  notices.show("Link copied");
  await expect.element(screen.getByRole("status")).toBeVisible();
  flush(screen.getByRole("status").element(), screen.container);
});

test("the way back to the private window sits flush with the column's edges", async () => {
  const screen = await render(PrivateReturn);
  const button = screen.getByRole("button", { name: /Back to private window/u });
  await expect.element(button).toBeVisible();
  flush(button.element(), screen.container);
});

test("a notice's live region is in the page before its words, so they are read out", async () => {
  const screen = await render(SidebarNotice);
  const first: string[] = [];
  const watch = new MutationObserver((records) => {
    for (const record of records)
      for (const node of record.addedNodes)
        if (node instanceof HTMLElement && node.getAttribute("role") === "status")
          first.push(node.textContent?.trim() ?? "");
  });
  watch.observe(screen.container, { childList: true, subtree: true });
  notices.show("2 pages could not be moved.");
  const region = screen.getByRole("status");
  await expect.element(region).toHaveTextContent("2 pages could not be moved.");
  watch.disconnect();
  expect(first).toEqual([""]);
});
