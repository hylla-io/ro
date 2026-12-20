import { expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import "$styles/global.css";
import AboutLinks from "../components/about/AboutLinks.svelte";

const native = vi.hoisted(() => ({ open: vi.fn(async () => true) }));

vi.mock("$shared/platform", () => ({ IS_MAC: false, IS_WINDOWS: true }));
vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings({ browserOpenUrl: native.open as never });
});

test("with no pages of ro's own, About offers no links and no empty list", async () => {
  const screen = await render(AboutLinks);
  expect(screen.getByRole("navigation").query()).toBeNull();
  expect(screen.getByRole("link").query()).toBeNull();
  expect(native.open).not.toHaveBeenCalled();
});
