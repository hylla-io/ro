import { expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import ProxyRows from "../components/ProxyRows.svelte";

vi.mock("$shared/platform", () => ({ IS_MAC: false, IS_WINDOWS: true }));
vi.mock("$domain/preferences", () => ({
  preferences: {
    value: (key: string) => (key === "network.proxy" ? "system" : ""),
    saving: () => false,
    saveFailed: () => false,
    set: vi.fn(),
  },
}));

// On Windows too, ro's own requests (search suggestions, AI calls) do not go
// through the proxy set here, and the proxy applies after a restart.
test("on Windows the setting says it covers web pages only", async () => {
  const screen = await render(ProxyRows);
  await expect.element(screen.getByRole("heading", { name: "Proxy for web pages" })).toBeVisible();
  expect(screen.container.textContent).toContain(
    "Web pages use the proxy you set here. Some of ro's own requests do not, such as search suggestions and AI calls. Applies after you restart ro.",
  );
});
