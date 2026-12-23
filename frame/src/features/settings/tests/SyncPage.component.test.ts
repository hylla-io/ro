import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
import type {
  SyncJoinStart,
  SyncJoinState,
  SyncLinkRequest,
  SyncLinkStart,
  SyncLinkState,
  SyncRemoved,
  SyncRemoveOutcome,
  SyncRemovePlan,
  SyncAway,
  SyncRooms,
  SyncStatus,
} from "$shared/ipc/bindings";
import { devices } from "$domain/devices";
import * as notices from "$session/notice.svelte";
import { pressTab } from "$shared/testing/keyboard";
import SyncPage from "../components/sections/SyncPage.svelte";

const LINK =
  "ro-sync://pair?v=1&mac=m1&device=dev-ipad&host=mac.tail.ts.net&ips=100.64.0.1&port=47821&secret=s3cr3t";

const noRooms = vi.hoisted(() => (): SyncRooms => ({
  offered: false,
  keeper: null,
  on: false,
  pending: 0,
  reach: null,
  last_ok: null,
  own: [],
  claimed: false,
  claimed_by: null,
  pages_only_here: 0,
  phones: 0,
}));

const native = vi.hoisted(() => ({
  status: vi.fn(),
  setEnabled: vi.fn(),
  start: vi.fn(),
  state: vi.fn(),
  cancel: vi.fn(async (_id: string) => true),
  approve: vi.fn(),
  remove: vi.fn(
    async (_id: string, _keep: string[], _keepRemoved: string[]): Promise<SyncRemoveOutcome> => ({
      kind: "done",
    }),
  ),
  plan: vi.fn(async (_id: string): Promise<SyncRemovePlan> => ({
    allowed: true,
    added: [],
    had_removed: [],
  })),
  allow: vi.fn(async (_id: string) => true),
  bringBack: vi.fn(async (_id: string) => true),
  startOver: vi.fn(async () => true),
  rooms: vi.fn(async (): Promise<SyncRooms> => noRooms()),
  modal: vi.fn(async (_open: boolean) => {}),
  removed: vi.fn(async (): Promise<SyncRemoved[]> => []),
  restore: vi.fn(async (_id: string) => true),
  rename: vi.fn(),
  joinStart: vi.fn(),
  joinState: vi.fn(),
  joinCancel: vi.fn(async (_id: string) => true),
}));

vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings({
    syncStatus: native.status,
    syncSetEnabled: native.setEnabled,
    syncLinkStart: native.start,
    syncLinkState: native.state,
    syncLinkCancel: native.cancel,
    syncLinkApprove: native.approve,
    syncDeviceRemove: native.remove,
    syncDeviceRemovePlan: native.plan,
    syncDeviceAllow: native.allow,
    syncDeviceBringBack: native.bringBack,
    syncStartOver: native.startOver,
    chromeModal: native.modal,
    syncRemoved: native.removed,
    syncRestore: native.restore,
    syncSetName: native.rename,
    syncJoinStart: native.joinStart,
    syncJoinState: native.joinState,
    syncJoinCancel: native.joinCancel,
    agentWorkStatus: async () => ({ computers: [], failed: false }),
    syncRooms: native.rooms,
  });
});

function status(overrides: Partial<SyncStatus> = {}): SyncStatus {
  return {
    available: true,
    computer: { name: "Studio Mac", chosen: false, kind: "mac" },
    enabled: true,
    tailscale: "connected",
    mac_name: "mac.tail.ts.net",
    devices: [
      {
        id: "dev-iphone",
        name: "iPhone",
        kind: null,
        last_seen: Math.floor(Date.now() / 1000) - 300,
      },
    ],
    requests: [],
    suggested_name: "iPad",
    full: false,
    careful_deletes: false,
    hosts: true,
    keeper: null,
    own_rooms: false,
    others: [],
    allow_again: [],
    away: [],
    clock_off_minutes: null,
    ...overrides,
  };
}

const code: SyncLinkStart = {
  kind: "code",
  code: {
    device_id: "dev-ipad",
    name: "iPad",
    link: LINK,
    qr_size: 21,
    qr_path: "M0 0h7v1h-7z",
    expires_at: Math.floor(Date.now() / 1000) + 600,
  },
};

const asking = (overrides: Partial<SyncLinkRequest> = {}): SyncLinkRequest => ({
  id: "dev-ipad",
  name: "iPad",
  code: "472 915",
  model: "iPad",
  contested: false,
  expires_at: Math.floor(Date.now() / 1000) + 600,
  ...overrides,
});

const waiting: SyncLinkState = { state: "waiting" };
const asks = (overrides: Partial<SyncLinkRequest> = {}): SyncLinkState => ({
  state: "asking",
  request: asking(overrides),
});

beforeEach(() => {
  native.remove.mockResolvedValue({ kind: "done" });
  native.plan.mockResolvedValue({ allowed: true, added: [], had_removed: [] });
  native.allow.mockResolvedValue(true);
  native.bringBack.mockResolvedValue(true);
  native.startOver.mockResolvedValue(true);
  native.rooms.mockResolvedValue(noRooms());
  native.removed.mockResolvedValue([]);
  native.restore.mockResolvedValue(true);
  native.status.mockResolvedValue(status());
  native.start.mockResolvedValue(code);
  native.state.mockResolvedValue(waiting);
  native.approve.mockResolvedValue("approved");
  native.joinStart.mockResolvedValue({
    kind: "asked",
    join_id: "join-1",
    code: "472 915",
    expires_at: Math.floor(Date.now() / 1000) + 600,
  } satisfies SyncJoinStart);
  native.joinState.mockResolvedValue({ state: "waiting" } satisfies SyncJoinState);
});
afterEach(() => vi.clearAllMocks());

const linkButton = () => page.getByRole("button", { name: "Add a device" });

test("the page says how Tailscale stands and lists your devices", async () => {
  await render(SyncPage);
  await expect.element(page.getByText("Connected as mac.tail.ts.net")).toBeVisible();
  await expect.element(page.getByRole("switch", { name: "Sync history" })).toBeChecked();
  // What the switch really carries, and what it does not.
  await expect
    .element(
      page.getByText(
        "While ro is open, the phones and tablets linked here sync history, rooms, Essentials and tabs with this computer. Your computers share the list of devices, and rooms only where you choose it. Off: nothing syncs, and devices stay linked.",
      ),
    )
    .toBeVisible();
  // One name for the list, as the section is called.
  await expect.element(page.getByRole("heading", { name: "Your devices", level: 2 })).toBeVisible();
  await expect.element(page.getByText("A device syncs until you remove it.")).toBeVisible();
  await expect.element(page.getByText(/Linked devices/u)).not.toBeInTheDocument();
  await expect.element(page.getByRole("heading", { name: "iPhone" })).toBeVisible();
  await expect.element(page.getByText("Last synced 5 minutes ago")).toBeVisible();
  // The note names the true button for each way in.
  await expect
    .element(
      page.getByText(
        "A phone or tablet scans a code and taps Pair. Another computer uses Join with a link. Then you choose Allow here.",
      ),
    )
    .toBeVisible();
  await expect.element(linkButton()).toBeEnabled();
});

test("without Tailscale the page says what to do and linking waits", async () => {
  // The window is already in front, as it is for a person at the page, so the
  // reading it takes on coming back is not counted as Check again's own.
  window.focus();
  await expect.poll(() => document.hasFocus()).toBe(true);
  native.status.mockResolvedValue(status({ tailscale: "signed_out", mac_name: null, devices: [] }));
  await render(SyncPage);
  await expect
    .element(page.getByText("Tailscale is not signed in. Open Tailscale and sign in"))
    .toBeVisible();
  await expect.element(page.getByText("No device is linked yet.")).toBeVisible();
  await expect.element(linkButton()).toBeDisabled();
  await expect
    .element(page.getByText("Connect Tailscale on this Mac to link a device."))
    .toBeVisible();
  native.status.mockResolvedValue(status());
  await page.getByRole("button", { name: "Check again" }).click();
  await expect.element(linkButton()).toBeEnabled();
  expect(native.status).toHaveBeenCalledTimes(2);
});

test("a code shows and waits for the device to scan; nothing reads as linked", async () => {
  await render(SyncPage);
  await linkButton().click();
  const dialog = page.getByRole("dialog");
  await expect.element(dialog.getByRole("textbox", { name: "Device name" })).toHaveValue("iPad");
  await dialog.getByRole("button", { name: "Show code" }).click();
  expect(native.start).toHaveBeenCalledWith("iPad");
  await expect.element(dialog.getByRole("img", { name: "QR code to link iPad" })).toBeVisible();
  await expect
    .element(dialog.getByText("Open the Camera on your phone or tablet and point it at this code."))
    .toBeVisible();
  // Apple's own words: the Camera shows a link at the bottom of the screen.
  await expect
    .element(
      dialog.getByText(
        "Then tap the link at the bottom of the Camera screen, and tap Pair. Next, choose Allow here.",
      ),
    )
    .toBeVisible();
  await expect
    .element(dialog.getByRole("status"))
    .toHaveTextContent("Waiting for the device to scan…");
  await expect.element(dialog.getByText(/The code works for (10:00|9:5\d)\./u)).toBeVisible();
  await new Promise((done) => setTimeout(done, 1500));
  await expect.element(dialog.getByRole("button", { name: "Allow" })).not.toBeInTheDocument();
  await expect.element(page.getByRole("heading", { name: "iPad" })).not.toBeInTheDocument();
  expect(native.approve).not.toHaveBeenCalled();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  expect(native.cancel).toHaveBeenCalledWith("dev-ipad");
});

test("a device that asks shows its code in the dialog, and Allow links it", async () => {
  await render(SyncPage);
  await linkButton().click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("button", { name: "Show code" }).click();
  await expect.element(dialog.getByRole("img", { name: "QR code to link iPad" })).toBeVisible();

  native.state.mockResolvedValue(asks());
  await expect
    .element(dialog.getByRole("status"), { timeout: 3000 })
    .toHaveTextContent("iPad asks to link. Choose Allow or Don’t allow.");
  await expect.element(dialog.getByText("iPad asks to link.", { exact: true })).toBeVisible();
  await expect.element(dialog.getByText("Check that it shows this code:")).toBeVisible();
  await expect.element(dialog.getByLabelText("Code 4 7 2 9 1 5")).toHaveTextContent("472 915");
  await expect
    .element(dialog.getByRole("img", { name: "QR code to link iPad" }))
    .not.toBeInTheDocument();
  await expect.element(dialog.getByText("Show link instead")).not.toBeInTheDocument();

  native.status.mockResolvedValue(
    status({
      devices: [...status().devices, { id: "dev-ipad", name: "iPad", kind: null, last_seen: null }],
    }),
  );
  await dialog.getByRole("button", { name: "Allow", exact: true }).click();
  expect(native.approve).toHaveBeenCalledWith("dev-ipad");
  // Allowed is not linked: the device has not reached the Mac since.
  await expect
    .element(dialog.getByRole("status"))
    .toHaveTextContent("Allowed iPad. Waiting for the device…");
  await expect.element(page.getByRole("heading", { name: "iPad" })).toBeVisible();
  await expect.element(page.getByText("Waiting for the device", { exact: true })).toBeVisible();
  await expect.element(page.getByRole("dialog"), { timeout: 4000 }).not.toBeInTheDocument();
  expect(native.cancel).not.toHaveBeenCalled();
});

test("Don't allow in the dialog refuses the device at once", async () => {
  await render(SyncPage);
  await linkButton().click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("button", { name: "Show code" }).click();
  native.state.mockResolvedValue(asks());
  await expect
    .element(dialog.getByRole("button", { name: "Don’t allow" }), { timeout: 3000 })
    .toBeVisible();
  await dialog.getByRole("button", { name: "Don’t allow" }).click();
  expect(native.cancel).toHaveBeenCalledWith("dev-ipad");
  expect(native.approve).not.toHaveBeenCalled();
  await expect
    .element(dialog.getByRole("status"))
    .toHaveTextContent("Did not allow iPad. It cannot join.");
});

test("Don't allow that comes too late does not say the device was refused", async () => {
  native.cancel.mockResolvedValueOnce(false);
  await render(SyncPage);
  await linkButton().click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("button", { name: "Show code" }).click();
  native.state.mockResolvedValue(asks());
  await expect
    .element(dialog.getByRole("button", { name: "Don’t allow" }), { timeout: 3000 })
    .toBeVisible();
  await dialog.getByRole("button", { name: "Don’t allow" }).click();
  expect(native.cancel).toHaveBeenCalledWith("dev-ipad");
  await expect
    .element(dialog.getByRole("alert"))
    .toMatchTextContent("This request is no longer waiting.");
  await expect.element(dialog.getByRole("status")).not.toMatchTextContent("Did not allow iPad.");
  await expect.element(dialog.getByRole("button", { name: "Allow", exact: true })).toBeDisabled();
});

test("a code two devices used cannot be approved", async () => {
  native.approve.mockResolvedValue("contested");
  await render(SyncPage);
  await linkButton().click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("button", { name: "Show code" }).click();
  native.state.mockResolvedValue(asks());
  await expect
    .element(dialog.getByRole("button", { name: "Allow", exact: true }), { timeout: 3000 })
    .toBeEnabled();
  await dialog.getByRole("button", { name: "Allow", exact: true }).click();
  await expect.element(dialog.getByRole("alert")).toMatchTextContent("Two devices used this code");
  await expect.element(dialog.getByRole("button", { name: "Allow", exact: true })).toBeDisabled();
});

test("closing the dialog while a device asks keeps it waiting for approval on the page", async () => {
  await render(SyncPage);
  await linkButton().click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("button", { name: "Show code" }).click();
  native.status.mockResolvedValue(status({ requests: [asking()] }));
  native.state.mockResolvedValue(asks());
  await expect
    .element(dialog.getByRole("button", { name: "Allow", exact: true }), { timeout: 3000 })
    .toBeVisible();
  await userEvent.keyboard("{Escape}");
  await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  expect(native.cancel).not.toHaveBeenCalled();
  await expect.element(page.getByText("Waiting for your approval")).toBeVisible();
  await expect.element(page.getByText("Asks to link. Check that it shows 472 915.")).toBeVisible();
  await expect.element(page.getByRole("button", { name: "Allow iPad", exact: true })).toBeEnabled();
});

test("the page lists each device that asks, with Allow and Don't allow", async () => {
  native.status.mockResolvedValue(
    status({
      requests: [
        asking(),
        asking({ id: "dev-other", name: "Work iPad", code: "118 204", contested: true }),
      ],
    }),
  );
  await render(SyncPage);
  await expect.element(page.getByText("Waiting for your approval")).toBeVisible();
  await expect
    .element(page.getByText("Allow a device only when its screen shows the same code."))
    .toBeVisible();
  await expect.element(page.getByText("Asks to link. Check that it shows 118 204.")).toBeVisible();
  await expect
    .element(page.getByRole("button", { name: "Allow Work iPad", exact: true }))
    .toBeDisabled();
  await expect.element(page.getByRole("alert")).toMatchTextContent("Two devices used this code");
  // Waiting devices are never listed as linked.
  await expect.element(page.getByRole("button", { name: "Remove iPad" })).not.toBeInTheDocument();

  native.status.mockResolvedValue(
    status({
      devices: [...status().devices, { id: "dev-ipad", name: "iPad", kind: null, last_seen: null }],
      requests: [asking({ id: "dev-other", name: "Work iPad", code: "118 204", contested: true })],
    }),
  );
  await page.getByRole("button", { name: "Allow iPad", exact: true }).click();
  expect(native.approve).toHaveBeenCalledWith("dev-ipad");
  await expect.element(page.getByRole("button", { name: "Remove iPad" })).toBeVisible();

  native.status.mockResolvedValue(
    status({
      devices: [...status().devices, { id: "dev-ipad", name: "iPad", kind: null, last_seen: null }],
    }),
  );
  await page.getByRole("button", { name: "Don’t allow Work iPad" }).click();
  expect(native.cancel).toHaveBeenCalledWith("dev-other");
  await expect.element(page.getByText("Waiting for your approval")).not.toBeInTheDocument();
});

test("closing the dialog before the device used the code withdraws it", async () => {
  await render(SyncPage);
  await linkButton().click();
  await page.getByRole("button", { name: "Show code" }).click();
  await expect.element(page.getByRole("img", { name: "QR code to link iPad" })).toBeVisible();
  await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click();
  await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  expect(native.cancel).toHaveBeenCalledWith("dev-ipad");
});

test("a device that cannot scan gets the link behind a disclosure", async () => {
  await render(SyncPage);
  await linkButton().click();
  await page.getByRole("button", { name: "Show code" }).click();
  const field = page.getByRole("textbox", { name: "Pairing link" });
  await expect.element(field).not.toBeInTheDocument();
  await page.getByText("Show link instead").click();
  await expect.element(field).toHaveValue(LINK);
  await expect.element(page.getByRole("button", { name: "Copy link" })).toBeVisible();
});

test("an expired code says so and offers a new one", async () => {
  native.state.mockResolvedValue({ state: "expired" });
  await render(SyncPage);
  await linkButton().click();
  await page.getByRole("button", { name: "Show code" }).click();
  await expect
    .element(page.getByRole("alert"), { timeout: 3000 })
    .toMatchTextContent("This code expired");
  await expect
    .element(page.getByRole("img", { name: "QR code to link iPad" }))
    .not.toBeInTheDocument();
  native.state.mockResolvedValue(waiting);
  await page.getByRole("button", { name: "Make a new code" }).click();
  await expect.element(page.getByRole("img", { name: "QR code to link iPad" })).toBeVisible();
  expect(native.start).toHaveBeenCalledTimes(2);
});

test("a name already in use is refused before a code is made", async () => {
  await render(SyncPage);
  await linkButton().click();
  const name = page.getByRole("textbox", { name: "Device name" });
  await name.fill("iphone");
  await expect.element(page.getByText("A linked device already has this name.")).toBeVisible();
  await expect.element(page.getByRole("button", { name: "Show code" })).toBeDisabled();
  expect(native.start).not.toHaveBeenCalled();
});

test("a code the Mac refuses to make says why in words", async () => {
  native.start.mockResolvedValue({ kind: "refused", reason: "offline" } satisfies SyncLinkStart);
  await render(SyncPage);
  await linkButton().click();
  await page.getByRole("button", { name: "Show code" }).click();
  await expect
    .element(page.getByRole("alert"))
    .toHaveTextContent("This Mac is not on Tailscale. Open Tailscale and sign in, then try again.");
});

test("Remove asks first, then unlinks the device", async () => {
  await render(SyncPage);
  await page.getByRole("button", { name: "Remove iPhone" }).click();
  const dialog = page.getByRole("dialog", { name: "Remove iPhone?" });
  await expect.element(dialog).toBeVisible();
  expect(native.remove).not.toHaveBeenCalled();
  native.status.mockResolvedValue(status({ devices: [] }));
  await dialog.getByRole("button", { name: "Remove" }).click();
  expect(native.plan).toHaveBeenCalledWith("dev-iphone");
  expect(native.remove).toHaveBeenCalledWith("dev-iphone", [], []);
  await expect.element(page.getByText("No device is linked yet.")).toBeVisible();
});

const record = (overrides: Partial<SyncRemoved> = {}): SyncRemoved => ({
  id: "7",
  kind: "page",
  name: "Wiki",
  space_name: "Work",
  pages: 1,
  by: "iPhone",
  removed_at: Math.floor(Date.now() / 1000) - 7200,
  ...overrides,
});

test("Recently removed lists what synced deletes removed, by name, when and where", async () => {
  native.removed.mockResolvedValue([
    record(),
    record({ id: "8", kind: "space", name: "Play", space_name: null, pages: 3, by: "Studio" }),
  ]);
  await render(SyncPage);
  const list = page.getByRole("list", { name: "Recently removed by sync" });
  await expect.element(list).toBeVisible();
  expect(list.getByRole("listitem").elements()).toHaveLength(2);
  await expect.element(list.getByRole("heading", { name: "Wiki" })).toBeVisible();
  await expect.element(list.getByText("From Work, removed on iPhone 2 h ago")).toBeVisible();
  await expect.element(list.getByText(/^Room with 3 pages, removed on Studio/u)).toBeVisible();
});

test("Restore puts a record back from the keyboard and focus moves to the next row", async () => {
  native.removed.mockResolvedValueOnce([record(), record({ id: "8", name: "Docs" })]);
  native.removed.mockResolvedValue([record({ id: "8", name: "Docs" })]);
  await render(SyncPage);
  const first = page.getByRole("button", { name: "Restore Wiki" });
  await expect.element(first).toBeVisible();
  (first.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  expect(native.restore).toHaveBeenCalledWith("7");
  await expect.element(first).not.toBeInTheDocument();
  await vi.waitFor(() =>
    expect(document.activeElement?.getAttribute("aria-label")).toBe("Restore Docs"),
  );
});

test("a restore that fails says so in its row, and an empty list says nothing was removed", async () => {
  native.restore.mockResolvedValue(false);
  native.removed.mockResolvedValueOnce([record()]);
  await render(SyncPage);
  await page.getByRole("button", { name: "Restore Wiki" }).click();
  await expect.element(page.getByRole("alert")).toMatchTextContent("It was not restored.");

  native.removed.mockResolvedValue([]);
  window.dispatchEvent(new CustomEvent(devices.DEVICES_CHANGED, { detail: true }));
  await expect.element(page.getByText("Nothing was removed in the last 30 days.")).toBeVisible();
});

test("this computer shows its name, and the keyboard renames it and hears the result", async () => {
  native.rename.mockResolvedValue({
    kind: "renamed",
    computer: { name: "Kitchen", chosen: true, kind: "mac" },
  });
  await render(SyncPage);
  await expect.element(page.getByRole("heading", { name: "This computer" })).toBeVisible();
  await expect.element(page.getByText("Studio Mac")).toBeVisible();
  const rename = page.getByRole("button", { name: "Rename this computer" });
  // The name comes first on the page, so it is the first stop.
  await pressTab();
  await expect.element(rename).toHaveFocus();
  await userEvent.keyboard("{Enter}");
  const field = page.getByRole("textbox", { name: "Computer name" });
  await expect.element(field).toHaveFocus();
  await expect.element(field).toHaveValue("Studio Mac");
  // The whole name is selected, so typing replaces it.
  await userEvent.keyboard("Kitchen{Enter}");
  expect(native.rename).toHaveBeenCalledExactlyOnceWith("Kitchen");
  await expect.element(field).not.toBeInTheDocument();
  await expect.element(page.getByText("Kitchen", { exact: true })).toBeVisible();
  await expect.element(rename).toHaveFocus();
  await expect
    .element(page.getByRole("status").filter({ hasText: "This computer is now called Kitchen." }))
    .toBeInTheDocument();
});

test("a name Rust refuses says why at the field, and Escape leaves the name as it was", async () => {
  native.rename.mockResolvedValue({ kind: "refused", reason: "too_long" });
  await render(SyncPage);
  const rename = page.getByRole("button", { name: "Rename this computer" });
  await rename.click();
  const field = page.getByRole("textbox", { name: "Computer name" });
  await field.fill("A name far longer than forty characters for sure");
  await page.getByRole("button", { name: "Save" }).click();
  await expect.element(field).toHaveAttribute("aria-invalid", "true");
  await expect.element(field).toHaveAccessibleDescription("Use 40 characters or fewer.");
  // Typing again clears the complaint until the next save.
  (field.element() as HTMLElement).focus();
  await userEvent.keyboard("x");
  await expect.element(field).not.toHaveAttribute("aria-invalid");
  await userEvent.keyboard("{Escape}");
  await expect.element(field).not.toBeInTheDocument();
  await expect.element(rename).toHaveFocus();
  await expect.element(page.getByText("Studio Mac")).toBeVisible();
});

test("linked devices show the names their people chose, with their kind", async () => {
  native.status.mockResolvedValue(
    status({
      devices: [
        {
          id: "dev-ipad",
          name: "Sofa",
          kind: "ipad",
          last_seen: Math.floor(Date.now() / 1000) - 300,
        },
        { id: "dev-iphone", name: "Sofa", kind: "iphone", last_seen: null },
      ],
    }),
  );
  await render(SyncPage);
  // Two devices may share a name; the kind tells them apart.
  await expect.element(page.getByText("iPad · Last synced 5 minutes ago")).toBeVisible();
  await expect.element(page.getByText("iPhone · Waiting for the device")).toBeVisible();
});

const minutesAgo = (minutes: number) => Math.floor(Date.now() / 1000) - minutes * 60;

test("a computer gets the link as text with Copy, and a name for a computer", async () => {
  const writeText = vi.spyOn(navigator.clipboard, "writeText").mockResolvedValue();
  await render(SyncPage);
  await linkButton().click();
  const dialog = page.getByRole("dialog", { name: "Add a device" });
  const kinds = dialog.getByRole("radiogroup", { name: "What do you want to add?" });
  const phone = kinds.getByRole("radio", { name: "A phone or tablet" });
  const computer = kinds.getByRole("radio", { name: "A computer" });
  await expect.element(phone).toBeChecked();
  const name = dialog.getByRole("textbox", { name: "Device name" });
  await expect.element(name).toHaveValue("iPad");
  // One tab stop for the choice; the arrows choose.
  (phone.element() as HTMLElement).focus();
  await userEvent.keyboard("{ArrowRight}");
  await expect.element(computer).toBeChecked();
  await expect.element(computer).toHaveFocus();
  await expect.element(name).toHaveValue("Mac");
  await dialog.getByRole("button", { name: "Show code" }).click();
  expect(native.start).toHaveBeenCalledWith("Mac");
  const field = dialog.getByRole("textbox", { name: "Link for your other computer" });
  await expect.element(field).toHaveValue(LINK);
  await expect
    .element(dialog.getByText("On your other computer, open ro. In Your devices, choose Join"))
    .toBeVisible();
  // No camera on a computer: no QR code and no disclosure.
  await expect.element(dialog.getByRole("img")).not.toBeInTheDocument();
  await expect.element(dialog.getByText("Show link instead")).not.toBeInTheDocument();
  await expect
    .element(dialog.getByRole("status").filter({ hasText: "Waiting for the other computer…" }))
    .toBeInTheDocument();
  await dialog.getByRole("button", { name: "Copy link" }).click();
  expect(writeText).toHaveBeenCalledWith(LINK);
  await expect.element(dialog.getByText("Link copied")).toBeVisible();
  writeText.mockRestore();
});

test("a name someone changed stays when the kind changes", async () => {
  await render(SyncPage);
  await linkButton().click();
  const dialog = page.getByRole("dialog");
  const name = dialog.getByRole("textbox", { name: "Device name" });
  await name.fill("Sofa");
  await dialog.getByRole("radio", { name: "A computer" }).click();
  await expect.element(name).toHaveValue("Sofa");
});

test("a computer that asks reads asks to join, with Allow and Don't allow", async () => {
  native.state.mockResolvedValue(asks({ id: "dev-air", name: "Air", model: "Mac" }));
  await render(SyncPage);
  await linkButton().click();
  const dialog = page.getByRole("dialog");
  await dialog.getByRole("radio", { name: "A computer" }).click();
  await dialog.getByRole("textbox", { name: "Device name" }).fill("Air");
  if (code.kind === "code")
    native.start.mockResolvedValue({ ...code, code: { ...code.code, name: "Air" } });
  await dialog.getByRole("button", { name: "Show code" }).click();
  expect(native.start).toHaveBeenCalledWith("Air");
  await expect
    .element(dialog.getByRole("status"), { timeout: 3000 })
    .toHaveTextContent("Air (Mac) asks to join.");
  await expect.element(dialog.getByText("Air (Mac) asks to join.").first()).toBeVisible();
  await expect.element(dialog.getByLabelText("Code 4 7 2 9 1 5")).toHaveTextContent("472 915");
  await expect.element(dialog.getByRole("button", { name: "Don’t allow" })).toBeVisible();
  await dialog.getByRole("button", { name: "Allow", exact: true }).click();
  expect(native.approve).toHaveBeenCalledWith("dev-air");
  await expect.element(dialog.getByRole("status")).toHaveTextContent("Allowed Air.");
});

test("the page lists a computer that asks with its words and buttons", async () => {
  native.status.mockResolvedValue(
    status({ requests: [asking({ id: "dev-air", name: "Air", model: "Windows" })] }),
  );
  await render(SyncPage);
  await expect
    .element(page.getByText("Air (Windows) asks to join. Check that it shows 472 915."))
    .toBeVisible();
  await expect.element(page.getByRole("button", { name: "Allow Air", exact: true })).toBeEnabled();
  await page.getByRole("button", { name: "Don’t allow Air" }).click();
  expect(native.cancel).toHaveBeenCalledWith("dev-air");
  await expect.poll(() => notices.notice()?.text).toBe("Did not allow Air. It cannot join.");
});

const joinButton = () => page.getByRole("button", { name: "Join with a link" });

test("Join with a link: paste, see the code, and a join announces itself and closes", async () => {
  await render(SyncPage);
  const opener = joinButton();
  // From the keyboard, so the opener holds focus as it would in the app.
  (opener.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  const dialog = page.getByRole("dialog", { name: "Join with a link" });
  const field = dialog.getByRole("textbox", { name: "Link from your other computer" });
  await expect.element(field).toHaveFocus();
  await expect.element(dialog.getByRole("button", { name: "Join", exact: true })).toBeDisabled();
  await userEvent.keyboard(LINK);
  await userEvent.keyboard("{Enter}");
  expect(native.joinStart).toHaveBeenCalledWith(LINK);
  const intro = dialog.getByText(
    "Check that your other computer shows the same code. Then allow this computer there.",
  );
  await expect.element(intro).toHaveFocus();
  await expect.element(dialog.getByLabelText("Code 4 7 2 9 1 5")).toHaveTextContent("472 915");
  await expect
    .element(dialog.getByRole("status"))
    .toHaveTextContent("Waiting for the other computer…");

  native.joinState.mockResolvedValue({ state: "joined", name: "Studio" });
  await expect.element(page.getByRole("dialog"), { timeout: 4000 }).not.toBeInTheDocument();
  expect(native.joinState).toHaveBeenCalledWith("join-1");
  expect(notices.notice()?.text).toBe("This computer joined Studio.");
  await expect.element(opener).toHaveFocus();
  // The page reads again: once on open, once after the join.
  await expect.poll(() => native.status.mock.calls.length).toBeGreaterThanOrEqual(2);
  expect(native.joinCancel).not.toHaveBeenCalled();
});

test("a join without a name says so plainly", async () => {
  native.joinState.mockResolvedValue({ state: "joined", name: null });
  await render(SyncPage);
  await joinButton().click();
  await page.getByRole("textbox", { name: "Link from your other computer" }).fill(LINK);
  await page.getByRole("dialog").getByRole("button", { name: "Join", exact: true }).click();
  await expect.element(page.getByRole("dialog"), { timeout: 4000 }).not.toBeInTheDocument();
  expect(notices.notice()?.text).toBe("This computer joined your other computer.");
});

test("an older ro on the other computer, or a no, says so", async () => {
  native.joinState.mockResolvedValue({ state: "old_version", name: "Studio" });
  await render(SyncPage);
  await joinButton().click();
  await page.getByRole("textbox", { name: "Link from your other computer" }).fill(LINK);
  await page.getByRole("dialog").getByRole("button", { name: "Join", exact: true }).click();
  const said = page.getByRole("alert");
  await expect
    .element(said, { timeout: 4000 })
    .toHaveTextContent("Studio runs an older ro. Update it to join.");
  await expect.element(said).toHaveFocus();
  await page.getByRole("button", { name: "Done" }).click();
  await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  expect(native.joinCancel).not.toHaveBeenCalled();

  native.joinState.mockResolvedValue({ state: "refused" });
  await joinButton().click();
  await page.getByRole("textbox", { name: "Link from your other computer" }).fill(LINK);
  await page.getByRole("dialog").getByRole("button", { name: "Join", exact: true }).click();
  await expect
    .element(page.getByRole("alert"), { timeout: 4000 })
    .toHaveTextContent("The other computer did not let this computer join.");
});

test("a link that cannot be used says why in one sentence", async () => {
  native.joinStart.mockResolvedValue({ kind: "refused", reason: "this_computer" });
  await render(SyncPage);
  await joinButton().click();
  await page.getByRole("textbox", { name: "Link from your other computer" }).fill(LINK);
  await page.getByRole("dialog").getByRole("button", { name: "Join", exact: true }).click();
  await expect
    .element(page.getByRole("alert"))
    .toHaveTextContent("This link was made on this computer. Paste it on your other computer.");
});

test("Cancel while the code shows withdraws the request", async () => {
  await render(SyncPage);
  await joinButton().click();
  await page.getByRole("textbox", { name: "Link from your other computer" }).fill(LINK);
  await page.getByRole("dialog").getByRole("button", { name: "Join", exact: true }).click();
  await expect.element(page.getByLabelText("Code 4 7 2 9 1 5")).toBeVisible();
  await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click();
  await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  expect(native.joinCancel).toHaveBeenCalledWith("join-1");
});

test("the clock notice, and who keeps the rooms, show in words", async () => {
  native.status.mockResolvedValue(status({ clock_off_minutes: 7, keeper: "Studio" }));
  await render(SyncPage);
  await expect
    .element(
      page.getByText(
        "This computer’s clock is off by about 7 minutes. Set the date and time to automatic.",
      ),
    )
    .toBeVisible();
  await expect
    .element(
      page.getByText(
        "Studio keeps your rooms. Your phones and tablets get rooms and tabs from it.",
      ),
    )
    .toBeVisible();
});

test("a computer that keeps its own rooms says so", async () => {
  native.status.mockResolvedValue(status({ own_rooms: true }));
  await render(SyncPage);
  await expect
    .element(page.getByText("This computer keeps its own rooms.", { exact: true }))
    .toBeVisible();
  await expect.element(page.getByText(/clock is off/u)).not.toBeInTheDocument();
});

test("linked devices: a computer, and a device heard from just now reads Awake", async () => {
  native.status.mockResolvedValue(
    status({
      devices: [
        { id: "dev-air", name: "Air", kind: "windows", last_seen: minutesAgo(1) },
        { id: "dev-iphone", name: "iPhone", kind: "iphone", last_seen: minutesAgo(5) },
      ],
    }),
  );
  await render(SyncPage);
  await expect.element(page.getByText("Windows · Awake")).toBeVisible();
  await expect.element(page.getByText("iPhone · Last synced 5 minutes ago")).toBeVisible();
});

test("devices linked elsewhere say how they stand, and Remove takes them off everywhere", async () => {
  native.status.mockResolvedValue(
    status({
      devices: [],
      others: [
        {
          id: "o-1",
          name: "Studio",
          kind: "mac",
          state: "awake",
          last_seen: minutesAgo(1),
          via: null,
          here_first: false,
        },
        {
          id: "o-2",
          name: "Air",
          kind: "mac",
          state: "away",
          last_seen: minutesAgo(5),
          via: null,
          here_first: false,
        },
        {
          id: "o-3",
          name: null,
          kind: "linux",
          state: "away",
          last_seen: null,
          via: null,
          here_first: false,
        },
        {
          id: "o-4",
          name: "Den",
          kind: "windows",
          state: "refused",
          last_seen: null,
          via: null,
          here_first: false,
        },
        {
          id: "o-5",
          name: "Loft",
          kind: "mac",
          state: "sync_off",
          last_seen: null,
          via: null,
          here_first: false,
        },
        {
          id: "o-6",
          name: "Sofa",
          kind: "ipad",
          state: "through",
          last_seen: null,
          via: "Studio",
          here_first: false,
        },
      ],
    }),
  );
  await render(SyncPage);
  await expect.element(page.getByText("Mac · Awake")).toBeVisible();
  await expect.element(page.getByText("Mac · Last seen 5 minutes ago")).toBeVisible();
  await expect.element(page.getByRole("heading", { name: "Another computer" })).toBeVisible();
  await expect.element(page.getByText("Linux · Not heard from yet")).toBeVisible();
  await expect
    .element(
      page.getByText("Windows · Den no longer lets this computer in. Join again with a new link."),
    )
    .toBeVisible();
  await expect.element(page.getByText("Mac · Sync is off on Loft.")).toBeVisible();
  await expect.element(page.getByText("iPad · Linked to Studio.")).toBeVisible();
  await expect.element(page.getByText("No device is linked yet.")).not.toBeInTheDocument();

  await page.getByRole("button", { name: "Remove Den" }).click();
  const dialog = page.getByRole("dialog", { name: "Remove Den?" });
  await expect
    .element(dialog)
    .toHaveAccessibleDescription(/^It comes off every computer and stops syncing\./u);
  await dialog.getByRole("button", { name: "Remove" }).click();
  expect(native.remove).toHaveBeenCalledWith("o-4", [], []);
  await expect.poll(() => notices.notice()?.text).toBe("Removed Den");
});

test("a computer that joined another shows only what it can do", async () => {
  native.status.mockResolvedValue(
    status({
      hosts: false,
      computer: { name: "Air", chosen: true, kind: "windows" },
      devices: [],
      requests: [asking()],
      keeper: "Studio",
      others: [
        {
          id: "o-1",
          name: "Studio",
          kind: "mac",
          state: "awake",
          last_seen: minutesAgo(1),
          via: null,
          here_first: false,
        },
      ],
    }),
  );
  await render(SyncPage);
  await expect.element(page.getByRole("heading", { name: "This computer" })).toBeVisible();
  await expect.element(page.getByRole("switch", { name: "Sync history" })).toBeVisible();
  await expect
    .element(
      page.getByText(
        "Studio keeps your rooms. Your phones and tablets get rooms and tabs from it.",
      ),
    )
    .toBeVisible();
  await expect.element(page.getByText("Mac · Awake")).toBeVisible();
  await expect.element(joinButton()).toBeEnabled();
  await expect.element(linkButton()).not.toBeInTheDocument();
  await expect.element(page.getByText("Waiting for your approval")).not.toBeInTheDocument();
  await expect
    .element(page.getByRole("switch", { name: "Keep what other devices remove" }))
    .not.toBeInTheDocument();
  await expect.element(page.getByText("Recently removed by sync")).not.toBeInTheDocument();
  // The keyboard walks: Rename, Check again, the sync switch, Remove Studio, then Join.
  for (let stop = 0; stop < 5; stop += 1) await pressTab();
  await expect.element(joinButton()).toHaveFocus();
  await userEvent.keyboard("{Enter}");
  await expect.element(page.getByRole("dialog", { name: "Join with a link" })).toBeVisible();
});

test("on a computer that joined another, Remove says when the removal takes hold", async () => {
  native.status.mockResolvedValue(
    status({
      hosts: false,
      computer: { name: "Air", chosen: true, kind: "mac" },
      devices: [],
      keeper: "my-mac",
      others: [
        {
          id: "o-1",
          name: "my-mac",
          kind: "mac",
          state: "awake",
          last_seen: minutesAgo(1),
          via: null,
          here_first: false,
        },
        {
          id: "o-2",
          name: "Pocket",
          kind: "iphone",
          state: "through",
          last_seen: null,
          via: "my-mac",
          here_first: false,
        },
      ],
    }),
  );
  await render(SyncPage);
  await page.getByRole("button", { name: "Remove Pocket" }).click();
  const dialog = page.getByRole("dialog", { name: "Remove Pocket?" });
  await expect
    .element(dialog)
    .toHaveAccessibleDescription(
      "It comes off every computer and stops syncing. my-mac stops letting it in as soon as my-mac hears of this. That needs both computers awake. History already synced stays.",
    );
  await dialog.getByRole("button", { name: "Cancel" }).click();
  expect(native.remove).not.toHaveBeenCalled();
});

test("on the computer that keeps the rooms, Remove makes no promise about waiting", async () => {
  native.status.mockResolvedValue(
    status({
      keeper: "Studio Mac",
      others: [
        {
          id: "o-2",
          name: "Air",
          kind: "mac",
          state: "away",
          last_seen: null,
          via: null,
          here_first: false,
        },
      ],
    }),
  );
  await render(SyncPage);
  await page.getByRole("button", { name: "Remove Air" }).click();
  const dialog = page.getByRole("dialog", { name: "Remove Air?" });
  await expect
    .element(dialog)
    .toHaveAccessibleDescription(/^It comes off every computer and stops syncing\. History/u);
});

const studio = (overrides: Partial<SyncStatus["others"][number]> = {}) => ({
  id: "o-1",
  name: "my-studio",
  kind: "mac",
  state: "away" as const,
  last_seen: null,
  via: null,
  here_first: false,
  ...overrides,
});

/** A day in Unix seconds, at noon local time. */
const day = (year: number, month: number, date: number) =>
  Math.floor(new Date(year, month - 1, date, 12).getTime() / 1000);
const dayText = (seconds: number, withYear = false) =>
  new Intl.DateTimeFormat(undefined, {
    day: "numeric",
    month: "long",
    ...(withYear ? { year: "numeric" } : {}),
  }).format(new Date(seconds * 1000));

test("Remove lists the devices added from it, none kept, and sends only the ones checked", async () => {
  const thisYear = new Date().getFullYear();
  const lately = day(thisYear, 1, 2);
  const longAgo = day(thisYear - 1, 3, 3);
  native.status.mockResolvedValue(status({ devices: [], others: [studio()] }));
  native.plan.mockResolvedValue({
    allowed: true,
    added: [
      {
        id: "a-1",
        name: "my-air",
        vouched: true,
        kind: "mac",
        by: "my-studio",
        by_vouched: true,
        added_at: lately,
      },
      {
        id: "a-2",
        name: "Air",
        vouched: false,
        kind: "iphone",
        by: "my-air",
        by_vouched: true,
        added_at: null,
      },
      {
        id: "a-3",
        name: null,
        vouched: false,
        kind: null,
        by: null,
        by_vouched: false,
        added_at: null,
      },
      {
        id: "a-4",
        name: "my-tab",
        vouched: true,
        kind: "ipad",
        by: null,
        by_vouched: false,
        added_at: longAgo,
      },
      {
        id: "a-5",
        name: "my-pad",
        vouched: true,
        kind: "ipad",
        by: "Pad",
        by_vouched: false,
        added_at: null,
      },
    ],
    had_removed: [],
  });
  await render(SyncPage);
  await page.getByRole("button", { name: "Remove my-studio" }).click();
  expect(native.plan).toHaveBeenCalledWith("o-1");
  const dialog = page.getByRole("dialog", { name: "Remove my-studio?" });
  const group = dialog.getByRole("group", {
    name: "These were added from my-studio: my-air, calls itself “Air”, Unnamed device, my-tab, and my-pad. Keep them?",
  });
  await expect.element(group).toBeVisible();
  await expect
    .element(dialog.getByText("Check only a device you know. The rest are removed."))
    .toBeVisible();
  const air = group.getByRole("checkbox", { name: "my-air" });
  // A name the device gives itself is never shown as a plain name.
  const phone = group.getByRole("checkbox", { name: "calls itself “Air”" });
  const unnamed = group.getByRole("checkbox", { name: "Unnamed device" });
  const tab = group.getByRole("checkbox", { name: "my-tab" });
  for (const box of [air, phone, unnamed, tab]) await expect.element(box).not.toBeChecked();
  // Each says what it is, where it came from and when, leaving out what is not known.
  await expect
    .element(air)
    .toHaveAccessibleDescription(`Mac, added from my-studio on ${dayText(lately)}`);
  await expect.element(phone).toHaveAccessibleDescription("iPhone, added from my-air");
  await expect.element(unnamed).toHaveAccessibleDescription("");
  await expect.element(tab).toHaveAccessibleDescription(`iPad, added on ${dayText(longAgo, true)}`);
  // The device that added it is named in its own words when this computer did not name it.
  await expect
    .element(group.getByRole("checkbox", { name: "my-pad" }))
    .toHaveAccessibleDescription("iPad, added from a device that calls itself “Pad”");
  await expect.element(group.getByText("iPhone, added from my-air")).toBeVisible();
  // Real checkboxes, walked and changed from the keyboard.
  (air.element() as HTMLElement).focus();
  await pressTab();
  await expect.element(phone).toHaveFocus();
  await userEvent.keyboard(" ");
  await expect.element(phone).toBeChecked();
  await dialog.getByRole("button", { name: "Remove", exact: true }).click();
  expect(native.remove).toHaveBeenCalledWith("o-1", ["a-2"], []);
  await expect.poll(() => notices.notice()?.text).toBe("Removed my-studio");
});

test("what it had removed comes back unless kept removed, and a device here first says it comes back", async () => {
  native.status.mockResolvedValue(status({ devices: [], others: [studio()] }));
  native.plan.mockResolvedValue({
    allowed: true,
    added: [
      {
        id: "a-1",
        name: "my-air",
        vouched: true,
        kind: "mac",
        by: null,
        by_vouched: false,
        added_at: null,
      },
    ],
    had_removed: [
      {
        id: "h-1",
        name: "my-mini",
        vouched: true,
        kind: "mac",
        by: "my-studio",
        by_vouched: true,
        can_keep_removed: true,
      },
      {
        id: "h-2",
        name: null,
        vouched: false,
        kind: "iphone",
        by: "my-studio",
        by_vouched: true,
        can_keep_removed: false,
      },
      {
        id: "h-3",
        name: "my-pad",
        vouched: true,
        kind: "ipad",
        by: "my-air",
        by_vouched: true,
        can_keep_removed: true,
      },
    ],
  });
  await render(SyncPage);
  await page.getByRole("button", { name: "Remove my-studio" }).click();
  const dialog = page.getByRole("dialog", { name: "Remove my-studio?" });
  const studioGroup = dialog.getByRole("group", {
    name: "my-studio had removed: my-mini and iPhone. Each comes back when you remove my-studio, unless you keep it removed.",
  });
  const airGroup = dialog.getByRole("group", {
    name: "my-air had removed: my-pad. Each comes back when you remove my-studio, unless you keep it removed.",
  });
  const mini = studioGroup.getByRole("checkbox", { name: "Keep my-mini removed" });
  const pad = airGroup.getByRole("checkbox", { name: "Keep my-pad removed" });
  // Nothing is kept removed until the person checks it.
  await expect.element(mini).not.toBeChecked();
  await expect.element(pad).not.toBeChecked();
  await expect
    .element(studioGroup.getByText("iPhone was here before this computer, so it comes back."))
    .toBeVisible();
  expect(studioGroup.getByRole("checkbox").elements()).toHaveLength(1);
  // From the last kept box the keyboard walks on into what was removed.
  (dialog.getByRole("checkbox", { name: "my-air" }).element() as HTMLElement).focus();
  await pressTab();
  await expect.element(mini).toHaveFocus();
  await pressTab();
  await expect.element(pad).toHaveFocus();
  await userEvent.keyboard(" ");
  await expect.element(pad).toBeChecked();
  await dialog.getByRole("button", { name: "Remove", exact: true }).click();
  expect(native.remove).toHaveBeenCalledWith("o-1", [], ["h-3"]);
});

test("names this computer did not give are said as the device's own words in the dialog", async () => {
  native.status.mockResolvedValue(status({ devices: [], others: [studio()] }));
  native.plan.mockResolvedValue({
    allowed: true,
    added: [],
    had_removed: [
      {
        id: "h-1",
        name: "Old phone",
        vouched: false,
        kind: "iphone",
        by: "Studio",
        by_vouched: false,
        can_keep_removed: true,
      },
      {
        id: "h-2",
        name: "Tab",
        vouched: false,
        kind: "ipad",
        by: "my-air",
        by_vouched: true,
        can_keep_removed: false,
      },
    ],
  });
  await render(SyncPage);
  await page.getByRole("button", { name: "Remove my-studio" }).click();
  const dialog = page.getByRole("dialog", { name: "Remove my-studio?" });
  const own = dialog.getByRole("group", {
    name: "A device that calls itself “Studio” had removed: a device that calls itself “Old phone”. Each comes back when you remove my-studio, unless you keep it removed.",
  });
  const box = own.getByRole("checkbox", {
    name: "Keep a device that calls itself “Old phone” removed",
  });
  await expect.element(box).not.toBeChecked();
  await expect
    .element(
      dialog.getByText(
        "A device that calls itself “Tab” was here before this computer, so it comes back.",
      ),
    )
    .toBeVisible();
  // A plain name never stands for one the device gave itself.
  expect(dialog.getByText(/^Old phone$|^Studio$|^Tab$/u).elements()).toHaveLength(0);
  await box.click();
  await dialog.getByRole("button", { name: "Remove", exact: true }).click();
  expect(native.remove).toHaveBeenCalledWith("o-1", [], ["h-1"]);
});

test("a computer that can no longer add devices is offered Allow again, and the answer is said", async () => {
  native.status.mockResolvedValue(
    status({
      devices: [],
      others: [studio(), studio({ id: "o-2", name: "my-air" })],
      allow_again: ["o-1"],
    }),
  );
  await render(SyncPage);
  await expect
    .element(page.getByText("my-studio can no longer add devices. Allow it again to change that."))
    .toBeVisible();
  await expect
    .element(page.getByRole("button", { name: "Allow my-air again" }))
    .not.toBeInTheDocument();
  // Refused: the row stays as it was, and says so.
  native.allow.mockResolvedValueOnce(false);
  const allow = page.getByRole("button", { name: "Allow my-studio again" });
  await expect.element(allow).toHaveTextContent("Allow again");
  await allow.click();
  expect(native.allow).toHaveBeenCalledWith("o-1");
  await expect
    .poll(() => notices.notice()?.text)
    .toBe("This computer could not allow my-studio again.");
  await expect.element(allow).toBeVisible();
  // Kept: the status is read again, the line goes, and the focus lands on the row's Remove.
  native.status.mockResolvedValue(
    status({ devices: [], others: [studio(), studio({ id: "o-2", name: "my-air" })] }),
  );
  const reads = native.status.mock.calls.length;
  await allow.click();
  await expect.poll(() => notices.notice()?.text).toBe("my-studio can add devices again.");
  expect(native.status.mock.calls.length).toBeGreaterThan(reads);
  await expect.element(allow).not.toBeInTheDocument();
  await expect.element(page.getByRole("button", { name: "Remove my-studio" })).toHaveFocus();
});

test("with nothing added from it, the dialog asks as before and keeps none", async () => {
  native.status.mockResolvedValue(status({ devices: [], others: [studio()] }));
  await render(SyncPage);
  await page.getByRole("button", { name: "Remove my-studio" }).click();
  const dialog = page.getByRole("dialog", { name: "Remove my-studio?" });
  await expect.element(dialog).toBeVisible();
  await expect.element(dialog.getByRole("checkbox")).not.toBeInTheDocument();
  await dialog.getByRole("button", { name: "Remove", exact: true }).click();
  expect(native.remove).toHaveBeenCalledWith("o-1", [], []);
});

test("a device that was here first offers no Remove and says why in words", async () => {
  native.status.mockResolvedValue(
    status({
      devices: [],
      others: [
        studio({ here_first: true }),
        studio({ id: "o-2", name: null, kind: "linux", here_first: true }),
        studio({ id: "o-3", name: "my-air" }),
      ],
    }),
  );
  await render(SyncPage);
  await expect
    .element(
      page.getByText(
        "my-studio was here first. Only it, or a device added before it, can remove it.",
      ),
    )
    .toBeVisible();
  await expect
    .element(
      page.getByText(
        "This device was here first. Only it, or a device added before it, can remove it.",
      ),
    )
    .toBeVisible();
  await expect
    .element(page.getByRole("button", { name: "Remove my-studio" }))
    .not.toBeInTheDocument();
  await expect
    .element(page.getByRole("button", { name: "Remove Another computer" }))
    .not.toBeInTheDocument();
  await expect.element(page.getByRole("button", { name: "Remove my-air" })).toBeVisible();
});

test("a plan that says no opens no dialog and says why", async () => {
  native.status.mockResolvedValue(status({ devices: [], others: [studio()] }));
  native.plan.mockResolvedValue({ allowed: false, added: [], had_removed: [] });
  await render(SyncPage);
  await page.getByRole("button", { name: "Remove my-studio" }).click();
  await expect
    .poll(() => notices.notice()?.text)
    .toBe(
      "This computer cannot remove my-studio: my-studio was here first. To cut it off, use Start over on a device you still have.",
    );
  await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  expect(native.remove).not.toHaveBeenCalled();
});

test("each answer to a removal is said in words", async () => {
  const cases: [SyncRemoveOutcome, string][] = [
    [
      { kind: "here_first", name: "my-studio" },
      "This computer cannot remove my-studio: my-studio was here first. To cut it off, use Start over on a device you still have.",
    ],
    [
      { kind: "here_first", name: null },
      "This computer cannot remove my-air: my-air was here first. To cut it off, use Start over on a device you still have.",
    ],
    [{ kind: "unknown" }, "That device is no longer here."],
  ];
  for (const [outcome, words] of cases) {
    native.status.mockResolvedValue(status({ devices: [], others: [studio({ name: "my-air" })] }));
    native.remove.mockResolvedValueOnce(outcome);
    const screen = await render(SyncPage);
    await page.getByRole("button", { name: "Remove my-air" }).click();
    const dialog = page.getByRole("dialog", { name: "Remove my-air?" });
    await dialog.getByRole("button", { name: "Remove", exact: true }).click();
    await expect.poll(() => notices.notice()?.text).toBe(words);
    await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
    screen.unmount();
  }

  native.status.mockResolvedValue(status({ devices: [], others: [studio({ name: "my-air" })] }));
  native.remove.mockResolvedValueOnce({ kind: "failed" });
  await render(SyncPage);
  await page.getByRole("button", { name: "Remove my-air" }).click();
  const dialog = page.getByRole("dialog", { name: "Remove my-air?" });
  await dialog.getByRole("button", { name: "Remove", exact: true }).click();
  await expect
    .element(dialog.getByRole("alert"))
    .toHaveTextContent("The device was not removed. Try again.");
});

/** A device that does not stand any more, as Your devices lists it. */
const away = (overrides: Partial<SyncAway> = {}): SyncAway => ({
  device: { id: "w-1", name: "my-mini", vouched: true },
  kind: "mac",
  why: "removed",
  by: { id: "o-2", name: "my-air", vouched: true },
  by_away: null,
  at: null,
  can_bring_back: false,
  had_removed: [],
  ...overrides,
});

test("devices that left or were removed are listed with why, in words", async () => {
  const lately = day(new Date().getFullYear(), 1, 2);
  native.status.mockResolvedValue(
    status({
      devices: [],
      others: [studio({ id: "o-2", name: "my-air" })],
      away: [
        away({
          at: lately,
          had_removed: [
            { id: "h-1", name: "Old phone", vouched: false },
            { id: "h-2", name: "my-pad", vouched: true },
          ],
        }),
        away({
          device: { id: "w-2", name: "my-phone", vouched: true },
          kind: "iphone",
          why: "left",
          by: null,
          at: lately,
        }),
        away({
          device: { id: "w-3", name: "my-tab", vouched: true },
          kind: "ipad",
          why: "adder_gone",
          by_away: "removed",
          can_bring_back: true,
        }),
        away({
          device: { id: "w-4", name: "my-book", vouched: true },
          why: "adder_gone",
          by: { id: "x-1", name: "Studio", vouched: false },
          by_away: "left",
        }),
        away({
          device: { id: "w-5", name: "my-box", vouched: true },
          kind: null,
          why: "adder_gone",
          by_away: "adder_gone",
        }),
        away({
          device: { id: "w-6", name: "Pad", vouched: false },
          kind: "ipad",
          why: "key_held",
          by: { id: "o-3", name: "my-pad", vouched: true },
        }),
        away({
          device: { id: "w-7", name: null, vouched: false },
          kind: "iphone",
          why: "key_held",
          by: { id: "x-2", name: "Phone", vouched: false },
        }),
      ],
    }),
  );
  await render(SyncPage);
  const section = page.getByRole("region", { name: "Devices that left or were removed" });
  await expect.element(section).toBeVisible();
  const items = section.getByRole("listitem");
  await expect.poll(() => items.elements().length).toBe(7);
  const row = (at: number) => items.nth(at);
  const date = dayText(lately);
  // Removed: by whom and when, what its own removals were, and how to add it again.
  await expect
    .element(row(0).getByText(`Mac · Removed by my-air on ${date}`, { exact: true }))
    .toBeVisible();
  await expect
    .element(
      row(0).getByText(
        "It had removed: a device that calls itself “Old phone” and my-pad. That no longer counts.",
        { exact: true },
      ),
    )
    .toBeVisible();
  await expect
    .element(row(0).getByText("To add it again, link it again.", { exact: true }))
    .toBeVisible();
  await expect.element(row(1).getByText(`iPhone · Left on ${date}`, { exact: true })).toBeVisible();
  await expect
    .element(row(1).getByText("It left. To add it again, link it again.", { exact: true }))
    .toBeVisible();
  await expect
    .element(row(2).getByText("iPad · Added from my-air, which was removed", { exact: true }))
    .toBeVisible();
  await expect
    .element(row(2).getByRole("button", { name: "Bring back my-tab" }))
    .toHaveTextContent("Bring back");
  // Where this computer may not bring it back, the row says what would.
  await expect
    .element(
      row(3).getByText("Mac · Added from a device that calls itself “Studio”, which left", {
        exact: true,
      }),
    )
    .toBeVisible();
  await expect
    .element(
      row(3).getByText(
        "Only a computer added before a device that calls itself “Studio” can bring it back.",
        { exact: true },
      ),
    )
    .toBeVisible();
  await expect
    .element(row(4).getByText("Added from my-air, which is gone", { exact: true }))
    .toBeVisible();
  await expect.element(row(5).getByRole("heading")).toHaveTextContent("calls itself “Pad”");
  await expect
    .element(row(5).getByText("iPad · my-pad uses its key", { exact: true }))
    .toBeVisible();
  await expect
    .element(row(5).getByText("Remove my-pad to bring it back.", { exact: true }))
    .toBeVisible();
  await expect.element(row(6).getByRole("heading")).toHaveTextContent("iPhone");
  await expect
    .element(row(6).getByText("A device that calls itself “Phone” uses its key", { exact: true }))
    .toBeVisible();
  // Only the one row this computer can bring back has a button.
  expect(section.getByRole("button").elements()).toHaveLength(1);
});

test("with no device away, the section is not shown", async () => {
  await render(SyncPage);
  await expect.element(page.getByRole("heading", { name: "Your devices" })).toBeVisible();
  await expect
    .element(page.getByRole("heading", { name: "Devices that left or were removed" }))
    .not.toBeInTheDocument();
});

test("Bring back asks this computer, reads the page again and says how it went", async () => {
  const tab = away({
    device: { id: "w-3", name: "my-tab", vouched: true },
    kind: "ipad",
    why: "adder_gone",
    by_away: "removed",
    can_bring_back: true,
  });
  const box = away({
    device: { id: "w-5", name: "Box", vouched: false },
    why: "adder_gone",
    by_away: "left",
    can_bring_back: true,
  });
  native.status.mockResolvedValue(status({ devices: [], others: [], away: [tab, box] }));
  await render(SyncPage);
  // Refused (Start over may be running): the row stays, says so, and keeps the focus.
  native.bringBack.mockResolvedValueOnce(false);
  const bring = page.getByRole("button", { name: "Bring back my-tab" });
  await bring.click();
  expect(native.bringBack).toHaveBeenCalledWith("w-3");
  await expect.poll(() => notices.notice()?.text).toBe("my-tab could not be brought back.");
  await expect.element(bring).toHaveFocus();
  // Back: the status is read again and the device stands with the others.
  native.status.mockResolvedValue(
    status({
      devices: [],
      others: [studio({ id: "w-3", name: "my-tab", kind: "ipad" })],
      away: [box],
    }),
  );
  const reads = native.status.mock.calls.length;
  await bring.click();
  await expect.poll(() => notices.notice()?.text).toBe("my-tab is back.");
  expect(native.status.mock.calls.length).toBeGreaterThan(reads);
  await expect.element(bring).not.toBeInTheDocument();
  await expect.element(page.getByRole("button", { name: "Remove my-tab" })).toHaveFocus();
  // A name the device gave itself is said as its own, with a capital at the start.
  native.status.mockResolvedValue(status({ devices: [], others: [], away: [] }));
  await page.getByRole("button", { name: "Bring back a device that calls itself “Box”" }).click();
  await expect.poll(() => notices.notice()?.text).toBe("A device that calls itself “Box” is back.");
});

test("the keyboard reaches each Bring back in turn and presses it", async () => {
  native.status.mockResolvedValue(
    status({
      devices: [],
      others: [studio()],
      away: [
        away({ device: { id: "w-1", name: "my-mini", vouched: true }, can_bring_back: true }),
        away({ device: { id: "w-2", name: "my-tab", vouched: true }, why: "left" }),
        away({ device: { id: "w-3", name: "my-pad", vouched: true }, can_bring_back: true }),
      ],
    }),
  );
  await render(SyncPage);
  const startOver = page.getByRole("button", { name: "Start over" });
  await expect.element(startOver).toBeVisible();
  (startOver.element() as HTMLElement).focus();
  await pressTab();
  await expect.element(page.getByRole("button", { name: "Bring back my-mini" })).toHaveFocus();
  // A row with no button is passed over: its reason is text, not a control.
  await pressTab();
  const pad = page.getByRole("button", { name: "Bring back my-pad" });
  await expect.element(pad).toHaveFocus();
  await userEvent.keyboard("{Enter}");
  expect(native.bringBack).toHaveBeenCalledWith("w-3");
  await expect.poll(() => notices.notice()?.text).toBe("my-pad is back.");
});

const START_OVER =
  "Start over makes a new group with only this computer in it. Every other device stops syncing with this computer until you add it again. Your rooms and history stay on this computer.";

test("Start over asks in plain words, then makes a new group and reads the page again", async () => {
  native.status.mockResolvedValue(status({ others: [studio()] }));
  await render(SyncPage);
  const button = page.getByRole("button", { name: "Start over" });
  (button.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  const dialog = page.getByRole("dialog", { name: "Start over?" });
  await expect.element(dialog).toHaveAccessibleDescription(START_OVER);
  // Cancel changes nothing.
  await dialog.getByRole("button", { name: "Cancel" }).click();
  expect(native.startOver).not.toHaveBeenCalled();
  await expect.element(button).toHaveFocus();

  const reads = native.status.mock.calls.length;
  native.status.mockResolvedValue(status({ devices: [], others: [] }));
  await button.click();
  await page
    .getByRole("dialog", { name: "Start over?" })
    .getByRole("button", { name: "Start over" })
    .click();
  expect(native.startOver).toHaveBeenCalledTimes(1);
  await expect
    .poll(() => notices.notice()?.text)
    .toBe("Started over. This computer is in a new group on its own.");
  await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  await expect.poll(() => native.status.mock.calls.length).toBeGreaterThan(reads);
  // Alone again: nothing to start over from.
  await expect.element(page.getByRole("button", { name: "Start over" })).not.toBeInTheDocument();
});

test("on a computer that follows another's rooms, Start over says the rooms stay", async () => {
  native.status.mockResolvedValue(status({ hosts: false, keeper: "my-mac", devices: [] }));
  native.rooms.mockResolvedValue({ ...noRooms(), offered: true, on: true, keeper: "my-mac" });
  await render(SyncPage);
  await page.getByRole("button", { name: "Start over" }).click();
  await expect
    .element(page.getByRole("dialog", { name: "Start over?" }))
    .toHaveAccessibleDescription(`${START_OVER} The rooms from my-mac stay here as your own.`);
});

test("a computer that only could follow, or does not, hears no word about rooms", async () => {
  native.status.mockResolvedValue(status({ hosts: false, keeper: "my-mac", devices: [] }));
  native.rooms.mockResolvedValue({ ...noRooms(), offered: true, on: false, keeper: "my-mac" });
  await render(SyncPage);
  await page.getByRole("button", { name: "Start over" }).click();
  await expect
    .element(page.getByRole("dialog", { name: "Start over?" }))
    .toHaveAccessibleDescription(START_OVER);
});

test("Start over that fails says nothing changed and keeps the dialog", async () => {
  native.startOver.mockResolvedValue(false);
  await render(SyncPage);
  const before = notices.notice();
  await page.getByRole("button", { name: "Start over" }).click();
  const dialog = page.getByRole("dialog", { name: "Start over?" });
  await dialog.getByRole("button", { name: "Start over" }).click();
  await expect
    .element(dialog.getByRole("status"))
    .toHaveTextContent("Could not start over. Nothing changed.");
  // Nothing new is said as done.
  expect(notices.notice()).toBe(before);
});

test("a computer alone shows no Start over", async () => {
  native.status.mockResolvedValue(status({ devices: [], others: [], keeper: null }));
  await render(SyncPage);
  await expect.element(page.getByText("No device is linked yet.")).toBeVisible();
  await expect.element(page.getByRole("button", { name: "Start over" })).not.toBeInTheDocument();
});
