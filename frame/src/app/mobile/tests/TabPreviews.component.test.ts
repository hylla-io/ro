import { afterEach, expect, test } from "vitest";
import { render } from "vitest-browser-svelte";
import { page } from "vitest/browser";
import "../mobile.css";
import { MobileController } from "../controller.svelte";
import { createMockTransport } from "../mock";
import MobileApp from "../MobileApp.svelte";

// The phone's tab grid in WebKit: each card shows its page as it last
// looked once native captured it, a private tab never does, and a closed
// tab's picture goes with it.

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

async function phone() {
  await page.viewport(390, 844);
  const transport = createMockTransport({});
  const app = new MobileController(transport);
  await app.start();
  dispose = () => app.dispose();
  await render(MobileApp, { app, transport });
  return { app, transport };
}

const pictures = () => [...document.querySelectorAll<HTMLImageElement>(".card .shot img")];

test("a tab that left the screen shows its page on its card", async () => {
  const { app } = await phone();
  const first = app.state.activeId!;
  const second = app.state.tabs[1]!.id;
  await app.activate(second);
  expect(app.previewOf(first)).toMatch(/^data:image\/jpeg;base64,/u);
  app.open("tabs");
  await expect.poll(() => pictures().length).toBeGreaterThanOrEqual(1);
  const card = document.querySelector(".card[data-preview]")!;
  const picture = card.querySelector("img")!;
  // Decorative: the card's button is named by the tab's title.
  expect(picture.getAttribute("alt")).toBe("");
  expect(card.querySelector(".shot")!.getAttribute("aria-hidden")).toBe("true");
  // The close button keeps its 44-point target over the picture.
  const close = card.querySelector<HTMLElement>("button.close")!.getBoundingClientRect();
  expect(close.width).toBeGreaterThanOrEqual(44);
  expect(close.height).toBeGreaterThanOrEqual(44);
});

test("a private tab never has a picture, and a closed tab loses its own", async () => {
  const { app, transport } = await phone();
  const secret = await transport.invoke("tab_open", {
    url: "https://private.example/",
    private: true,
  });
  transport.capture(secret);
  expect(app.previewOf(secret)).toBeNull();
  const kept = app.state.tabs[0]!.id;
  transport.capture(kept);
  await expect.poll(() => app.previewOf(kept)).not.toBeNull();
  await app.closeTab(kept);
  await expect.poll(() => app.previewOf(kept)).toBeNull();
});
