import { afterEach, expect, test } from "vitest";
import { render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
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

test("a name a device gave itself is said as its claim in the list too", async () => {
  const { transport } = await phone();
  transport.remote((library) => {
    library.devices.push(
      { id: "pocket", name: "my-mac", kind: "iPhone", callsItself: true, tabs: [] },
      { id: "tab", name: "Sofa", kind: "iPad", callsItself: false, tabs: [] },
    );
  });
  await page.getByRole("button", { name: copy.devices, exact: true }).click();
  const sheet = page.getByRole("dialog", { name: copy.devices });
  await expect
    .element(sheet.getByRole("button", { name: /^“my-mac” \(calls itself so\)/u }))
    .toBeVisible();
  await expect.element(sheet.getByRole("button", { name: /^Sofa/u })).toBeVisible();
});

const group = (now: number) => [
  { id: "studio", name: "my-mac", kind: "mac", thisDevice: false, keepsRooms: true, first: true },
  {
    id: "phone",
    name: "Pocket",
    kind: "iPhone",
    thisDevice: true,
    keepsRooms: false,
    first: false,
  },
  {
    id: "air",
    name: "Air",
    kind: "mac",
    thisDevice: false,
    keepsRooms: false,
    lastSeen: now - 300,
    knownThrough: "my-mac",
    first: false,
  },
  { id: "tab", name: null, kind: "iPad", thisDevice: false, keepsRooms: false, first: false },
];

async function grouped(options: { holdsSignIns?: boolean } = {}) {
  await page.viewport(390, 844);
  const now = Math.floor(Date.now() / 1000);
  const transport = createMockTransport({ paired: true, household: group(now) });
  if (options.holdsSignIns) transport.remote((library) => (library.holdsSignIns = true));
  const app = new MobileController(transport);
  await app.start();
  dispose = () => app.dispose();
  await render(MobileApp, { app, transport });
  app.open("settings");
  return { app, transport };
}

test("Your devices lists every device in words, and says where the others are removed", async () => {
  await grouped();
  const list = page.getByRole("list", { name: copy.householdList });
  await expect.element(list).toBeVisible();
  const rows = list.getByRole("listitem");
  expect(rows.elements()).toHaveLength(4);
  const texts = rows.elements().map((row) => row.textContent?.replace(/\s+/gu, " ").trim());
  expect(texts).toEqual([
    `my-mac ${copy.deviceLine(`Mac · ${copy.householdFirst}`, copy.householdKeepsRooms)}`,
    `Pocket ${copy.deviceLine("iPhone", copy.householdThis)} ${copy.leave}`,
    `Air ${copy.deviceLine("Mac", copy.seen(copy.minutesAgo(5)))} ${copy.knownThrough("my-mac")} ${copy.removeOnFirst("my-mac")}`,
    `iPad ${copy.deviceLine("iPad", copy.householdNotHeard)} ${copy.removeOnFirst("my-mac")}`,
  ]);
  expect(copy.removeOnFirst("my-mac")).toBe("Remove it on my-mac.");
  // Shown once, under the computer it was introduced to; never as colour alone.
  expect(document.body.textContent?.split(copy.knownThrough("my-mac")).length).toBe(2);
  for (const row of rows.elements()) {
    expect(row.getBoundingClientRect().height).toBeGreaterThanOrEqual(44);
  }
  // The one control is this device's Leave; no other row has one.
  const buttons = list.element().querySelectorAll("button, a, input, [tabindex]");
  expect(buttons).toHaveLength(1);
  await expect
    .element(list.getByRole("button", { name: copy.leaveLabel, exact: true }))
    .toBeVisible();
  await expect
    .element(page.getByRole("button", { name: /^Remove (my-mac|Pocket|Air|iPad)$/u }))
    .not.toBeInTheDocument();
  // With the list, Leave sits in the row: the sync buttons have no second one.
  expect(page.getByRole("button", { name: copy.leaveLabel, exact: true }).elements()).toHaveLength(
    1,
  );
});

test("with no first computer named, the rows say to remove a device on the first computer", async () => {
  await page.viewport(390, 844);
  const household = group(Math.floor(Date.now() / 1000)).map((device) => ({
    ...device,
    first: false,
  }));
  const transport = createMockTransport({ paired: true, household });
  const app = new MobileController(transport);
  await app.start();
  dispose = () => app.dispose();
  await render(MobileApp, { app, transport });
  app.open("settings");
  expect(copy.removeOnFirst(null)).toBe("Remove it on your first computer.");
  await expect.element(page.getByText(copy.removeOnFirst(null)).first()).toBeVisible();
  // The Mac's row too: none is first, so none is spared the line.
  expect(page.getByText(copy.removeOnFirst(null)).elements()).toHaveLength(3);
});

test("Leave asks first in plain words, then unpairs, which leaves the group", async () => {
  const { app, transport } = await grouped();
  const leave = page.getByRole("button", { name: copy.leaveLabel, exact: true });
  expect((leave.element() as HTMLElement).offsetHeight).toBeGreaterThanOrEqual(44);
  (leave.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  expect(copy.leaveConfirm).toBe(
    "Leave the group? This device stops syncing and leaves for good. To come back, pair it again. History stays on this device.",
  );
  const confirm = page.getByRole("button", { name: copy.leaveLabel, exact: true });
  await expect.element(confirm).toHaveFocus();
  await expect.element(confirm).toHaveAccessibleDescription(copy.leaveConfirm);

  // Cancel changes nothing and gives the focus back to Leave.
  await userEvent.keyboard("{Tab}");
  await expect.element(page.getByRole("button", { name: copy.cancel, exact: true })).toHaveFocus();
  await userEvent.keyboard("{Enter}");
  expect(transport.calls.some((call) => call.command === "sync_unpair")).toBe(false);
  await expect.element(page.getByText(copy.leaveConfirm)).not.toBeInTheDocument();
  await expect.element(page.getByRole("button", { name: copy.leaveLabel })).toHaveFocus();

  await userEvent.keyboard("{Enter}");
  await userEvent.keyboard("{Enter}");
  await expect
    .poll(() => transport.calls.some((call) => call.command === "sync_unpair"))
    .toBe(true);
  await expect.poll(() => app.state.sync.paired).toBe(false);
});

test("Leave says sign-ins that wait for the Mac go with it", async () => {
  await grouped({ holdsSignIns: true });
  await page.getByRole("button", { name: copy.leaveLabel, exact: true }).click();
  await expect
    .element(page.getByRole("button", { name: copy.leaveLabel, exact: true }))
    .toHaveAccessibleDescription(copy.leaveConfirmSignIns);
});

test("with a Mac that shares no list, Leave stays under Sync now and asks first", async () => {
  const { app, transport } = await phone();
  app.open("settings");
  const leave = page.getByRole("button", { name: copy.leaveLabel, exact: true });
  await expect.element(leave).toBeVisible();
  await leave.click();
  const confirm = page.getByRole("button", { name: copy.leaveLabel, exact: true });
  await expect.element(confirm).toHaveAccessibleDescription(copy.leaveConfirm);
  await confirm.click();
  await expect
    .poll(() => transport.calls.some((call) => call.command === "sync_unpair"))
    .toBe(true);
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

test("a name a device gave itself is said as its claim; the first computer is marked by fact", async () => {
  await page.viewport(390, 844);
  const household = group(Math.floor(Date.now() / 1000)).map((device) =>
    device.id === "air" ? { ...device, name: "Desk", callsItself: true } : device,
  );
  const transport = createMockTransport({ paired: true, household });
  const app = new MobileController(transport);
  await app.start();
  dispose = () => app.dispose();
  await render(MobileApp, { app, transport });
  app.open("settings");
  const list = page.getByRole("list", { name: copy.householdList });
  await expect.element(list).toBeVisible();
  expect(copy.householdCallsItself("Desk")).toBe("calls itself “Desk”");
  expect(copy.householdFirst).toBe("Your first computer");
  const rows = list.getByRole("listitem").elements();
  expect(rows[2]?.textContent?.replace(/\s+/gu, " ").trim()).toMatch(/^calls itself “Desk” /u);
  expect(rows[0]?.textContent).toContain(copy.householdFirst);
});

test("a claimed name is marked in every sentence that says it, in Settings and under Devices", async () => {
  await page.viewport(390, 844);
  const now = Math.floor(Date.now() / 1000);
  const household = group(now).map((device) =>
    device.first || device.id === "air" ? { ...device, callsItself: true } : device,
  );
  const transport = createMockTransport({ paired: true, household });
  transport.remote((library) => {
    library.devices.push({ id: "air", name: "Air", kind: "Mac", lastSeen: now, tabs: [] });
  });
  const app = new MobileController(transport);
  await app.start();
  dispose = () => app.dispose();
  await app.setNavigation(true);
  await render(MobileApp, { app, transport });
  app.open("settings");
  const list = page.getByRole("list", { name: copy.householdList });
  await expect.element(list).toBeVisible();
  const row = list.getByRole("listitem").elements()[2]?.textContent ?? "";
  expect(row).toContain("Known through “my-mac” (calls itself so)");
  expect(row).toContain("Remove it on “my-mac” (calls itself so).");
  app.close();
  await page.getByRole("button", { name: copy.devices, exact: true }).click();
  await expect
    .element(
      page
        .getByRole("dialog", { name: copy.devices })
        .getByRole("button", { name: /^“Air” \(calls itself so\)/u }),
    )
    .toBeVisible();
});
