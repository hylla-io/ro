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

// On Windows too, ro's own requests follow the proxy set here, or are paused
// under SOCKS, and the proxy applies after a restart.
test("on Windows the setting says what uses the proxy and what is paused", async () => {
  const screen = await render(ProxyRows);
  await expect.element(screen.getByRole("heading", { name: "Proxy" })).toBeVisible();
  expect(screen.container.textContent).toContain(
    "Web pages and ro's own requests use the proxy you set here; a few, such as site icons, wait until no proxy is set. With a SOCKS proxy, ro's own requests are paused, such as search suggestions, AI calls and extension downloads. Sync over Tailscale never uses a proxy. Applies after you restart ro.",
  );
});
