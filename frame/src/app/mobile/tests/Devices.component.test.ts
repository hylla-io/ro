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

test("Your devices lists every device in words, and the computers it was introduced to", async () => {
  await page.viewport(390, 844);
  const now = Math.floor(Date.now() / 1000);
  const transport = createMockTransport({
    paired: true,
    household: [
      { id: "studio", name: "my-mac", kind: "mac", thisDevice: false, keepsRooms: true },
      { id: "phone", name: "Pocket", kind: "iPhone", thisDevice: true, keepsRooms: false },
      {
        id: "air",
        name: "Air",
        kind: "mac",
        thisDevice: false,
        keepsRooms: false,
        lastSeen: now - 300,
        knownThrough: "my-mac",
      },
      { id: "tab", name: null, kind: "iPad", thisDevice: false, keepsRooms: false },
    ],
  });
  const app = new MobileController(transport);
  await app.start();
  dispose = () => app.dispose();
  await render(MobileApp, { app, transport });
  app.open("settings");
  const list = page.getByRole("list", { name: copy.householdList });
  await expect.element(list).toBeVisible();
  const rows = list.getByRole("listitem");
  expect(rows.elements()).toHaveLength(4);
  const texts = rows.elements().map((row) => row.textContent?.replace(/\s+/gu, " ").trim());
  expect(texts).toEqual([
    `my-mac ${copy.deviceLine("Mac", copy.householdKeepsRooms)}`,
    `Pocket ${copy.deviceLine("iPhone", copy.householdThis)}`,
    `Air ${copy.deviceLine("Mac", copy.seen(copy.minutesAgo(5)))} ${copy.knownThrough("my-mac")}`,
    `iPad ${copy.deviceLine("iPad", copy.householdNotHeard)}`,
  ]);
  // Shown once, under the computer it was introduced to; never as colour alone.
  expect(document.body.textContent?.split(copy.knownThrough("my-mac")).length).toBe(2);
  for (const row of rows.elements()) {
    expect(row.getBoundingClientRect().height).toBeGreaterThanOrEqual(44);
  }
  // Nothing in the list takes the focus: it is read, not used.
  expect(list.element().querySelectorAll("button, a, input, [tabindex]")).toHaveLength(0);
  // The phone removes no other device; it says where that is done.
  await expect
    .element(page.getByText("Remove a device on one of your computers.", { exact: true }))
    .toBeVisible();
  await expect
    .element(page.getByRole("button", { name: /^Remove (my-mac|Pocket|Air|iPad)$/u }))
    .not.toBeInTheDocument();
});

test("a Mac that does not share the list shows none", async () => {
  const { app } = await phone();
  app.open("settings");
  await expect.element(page.getByRole("heading", { name: "Your devices" })).toBeVisible();
  expect(page.getByRole("list", { name: copy.householdList }).elements()).toHaveLength(0);
});

test("the phone's settings call the group Your devices", async () => {
  const { app } = await phone();
  app.open("settings");
  await expect.element(page.getByRole("heading", { name: "Your devices" })).toBeVisible();
  expect(copy.sync).toBe("Your devices");
});
