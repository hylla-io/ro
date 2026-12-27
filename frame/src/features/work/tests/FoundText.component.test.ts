import "$styles/global.css";
import { expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page } from "vitest/browser";
import type { RunResult } from "$shared/ipc/bindings";
import { reason } from "$shared/lib/tests/agent-runs";
import FoundText from "../components/remote/FoundText.svelte";

const native = vi.hoisted(() => ({ agentRunResult: vi.fn<() => Promise<RunResult | null>>() }));
vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings(native);
});

test("whatever comes is one piece of text: no markup, no link, no picture", async () => {
  const hostile = [
    '<img src="https://example.com/x.png" onerror="document.title=1">',
    "# Title and **bold** and ![p](https://example.com/p.png)",
    "[here](javascript:alert(1)) https://example.com/page",
    "<script>window.ran = true</script><a href='x'>x</a>",
    "  two spaces, and a last line  ",
  ].join("\n");
  native.agentRunResult.mockResolvedValue({ text: hostile, problem: null });
  await render(FoundText, { run: "r1", name: "my-mac" });
  const region = page.getByRole("region", { name: "Result from my-mac" });
  await expect.element(region).toBeVisible();
  const element = region.element();
  expect(element.childNodes).toHaveLength(1);
  expect(element.firstChild?.nodeType).toBe(Node.TEXT_NODE);
  expect(element.textContent).toBe(hostile);
  expect(document.querySelector("img, a, script[src*=example]")).toBeNull();
  expect("ran" in window).toBe(false);
  expect(getComputedStyle(element).whiteSpace).toContain("pre-wrap");
  await expect
    .element(page.getByText("This text comes from web pages and an AI model."))
    .toBeVisible();
});

test("a text that cannot be shown says why", async () => {
  native.agentRunResult.mockResolvedValue({ text: null, problem: reason("no_room") });
  await render(FoundText, { run: "r1", name: "my-mac" });
  await expect.element(page.getByText("This room is not in this window any more.")).toBeVisible();
  await expect.element(page.getByRole("region")).not.toBeInTheDocument();
});
