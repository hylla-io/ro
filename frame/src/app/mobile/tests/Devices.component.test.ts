import { afterEach, expect, test } from "vitest";
import { render } from "vitest-browser-svelte";
import { page } from "vitest/browser";
import "../mobile.css";
import { MobileController } from "../controller.svelte";
import { copy } from "../copy";
import { createMockTransport } from "../mock";
import MobileApp from "../MobileApp.svelte";

// The phone's list of devices: each row says its kind and how it stands in
// words, and the Mac it is linked to keeps the rooms.

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

async function phone() {
  await page.viewport(390, 844);
  const transport = createMockTransport({ paired: true });
  const app = new MobileController(transport);
  await app.start();
  dispose = () => app.dispose();
  await app.setNavigation(true);
  await render(MobileApp, { app, transport });
  return { app, transport };
}

test("each device says its kind and when it was seen, and the Mac keeps the rooms", async () => {
  const { transport } = await phone();
  const now = Math.floor(Date.now() / 1000);
  transport.remote((library) => {
    library.devices.push(
      { id: "air", name: "Air", kind: "Mac", lastSeen: now - 300, tabs: [] },
      { id: "studio", name: "Studio", kind: "Windows", lastSeen: null, tabs: [] },
    );
  });
  const mac = transport.snapshot().sync.macName ?? "";
  await page.getByRole("button", { name: copy.devices, exact: true }).click();
  const sheet = page.getByRole("dialog", { name: copy.devices });
  await expect.element(sheet.getByText(copy.keepsRooms(mac))).toBeVisible();
  const air = sheet.getByRole("button", { name: /^Air/ });
  await expect
    .element(air)
    .toMatchTextContent(copy.deviceLine("Mac", copy.seen(copy.minutesAgo(5))));
  expect(air.element().getBoundingClientRect().height).toBeGreaterThanOrEqual(44);
  // A computer that joined the Mac is as fresh as the last exchange with the Mac.
  const studio = sheet.getByRole("button", { name: /^Studio/ });
  await expect
    .element(studio)
    .toMatchTextContent(copy.deviceLine("Windows", copy.seen(copy.justNow)));
  await expect.element(studio).toMatchTextContent(/^Studio/u);
  const ipad = sheet.getByRole("button", { name: /^iPad/ });
  await expect.element(ipad).toMatchTextContent(/iPad · /u);
});

test("the phone's settings call the group Your devices", async () => {
  const { app } = await phone();
  app.open("settings");
  await expect.element(page.getByRole("heading", { name: "Your devices" })).toBeVisible();
  expect(copy.sync).toBe("Your devices");
});
