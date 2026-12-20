import { expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page } from "vitest/browser";
import SearchPage from "../components/sections/SearchPage.svelte";

vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings();
});

test("engine suggestions are off until turned on, and say what turning them on sends", async () => {
  render(SearchPage);
  const suggestions = page.getByRole("switch", { name: "Online search suggestions" });
  await expect.element(suggestions).toHaveAttribute("aria-checked", "false");
  await expect
    .element(
      page.getByText(
        "Off by default. On, ro sends what you type to your search engine before you press Enter, to show its suggestions. Matches from your history and tabs work either way and never leave this device.",
      ),
    )
    .toBeVisible();
});
