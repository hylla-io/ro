import { claims, gave } from "$shared/lib/tests/names";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
import type {
  SyncJoinStart,
  SyncJoinState,
  SyncLinkRequest,
  SyncLinkStart,
  SyncLinkState,
  SyncGone,
  SyncOther,
  SyncRemoved,
  SyncRemoveOutcome,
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
  remove: vi.fn(async (_id: string): Promise<SyncRemoveOutcome> => ({ kind: "done" })),
  stopHere: vi.fn(async (_id: string): Promise<boolean> => true),
  leave: vi.fn(async (): Promise<boolean> => true),
  startOver: vi.fn(async () => true),
  rooms: vi.fn(async (): Promise<SyncRooms> => noRooms()),
  modal: vi.fn(async (_open: boolean) => {}),
  removed: vi.fn(async (): Promise<SyncRemoved[]> => []),
  restore: vi.fn(async (_id: string) => true),
  rename: vi.fn(),
  joinStart: vi.fn(),
  joinState: vi.fn(),
  joinAgree: vi.fn<(id: string, agreed: string[]) => Promise<boolean>>(),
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
    syncDeviceStopHere: native.stopHere,
    syncLeave: native.leave,
    syncStartOver: native.startOver,
    chromeModal: native.modal,
    syncRemoved: native.removed,
    syncRestore: native.restore,
    syncSetName: native.rename,
    syncJoinStart: native.joinStart,
    syncJoinState: native.joinState,
    syncJoinAgree: native.joinAgree,
    syncJoinCancel: native.joinCancel,
    agentWorkStatus: async () => ({ computers: [], failed: false, full: false }),
    agentRunsForOthers: async () => ({
      shows: false,
      known: false,
      state: "taking",
      computers: [],
    }),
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
        name: gave("iPhone"),
        kind: null,
        last_seen: Math.floor(Date.now() / 1000) - 300,
        local_only: false,
      },
    ],
    requests: [],
    suggested_name: "iPad",
    full: false,
    careful_deletes: false,
    hosts: true,
    keeper: null,
    no_first: false,
    moved_by_older: false,
    looks_for_first: false,
    looks_long: false,
    first_answer: "settled",
    own_rooms: false,
    others: [],
    first: true,
    first_name: null,
    leaving: false,
    group_full: false,
    gone: [],
    clock_off_minutes: null,
    code_unsaved: false,
    may_be_first: false,
    out: null,
    split: null,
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
  native.stopHere.mockResolvedValue(true);
  native.leave.mockResolvedValue(true);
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
      devices: [
        ...status().devices,
        {
          id: "dev-ipad",
          name: gave("iPad"),
          kind: null,
          last_seen: null,
          local_only: false,
        },
      ],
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
      devices: [
        ...status().devices,
        {
          id: "dev-ipad",
          name: gave("iPad"),
          kind: null,
          last_seen: null,
          local_only: false,
        },
      ],
      requests: [asking({ id: "dev-other", name: "Work iPad", code: "118 204", contested: true })],
    }),
  );
  await page.getByRole("button", { name: "Allow iPad", exact: true }).click();
  expect(native.approve).toHaveBeenCalledWith("dev-ipad");
  await expect.element(page.getByRole("button", { name: "Remove iPad" })).toBeVisible();

  native.status.mockResolvedValue(
    status({
      devices: [
        ...status().devices,
        {
          id: "dev-ipad",
          name: gave("iPad"),
          kind: null,
          last_seen: null,
          local_only: false,
        },
      ],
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
  await page.getByRole("dialog").getByRole("button", { name: "Make a new code" }).click();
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
  expect(native.remove).toHaveBeenCalledWith("dev-iphone");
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
          name: gave("Sofa"),
          kind: "ipad",
          last_seen: Math.floor(Date.now() / 1000) - 300,
          local_only: false,
        },
        {
          id: "dev-iphone",
          name: gave("Sofa"),
          kind: "iphone",
          last_seen: null,
          local_only: false,
        },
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
  expect(native.joinStart).toHaveBeenCalledWith(LINK, []);
  const intro = dialog.getByText(
    "Check that your other computer shows the same code. Then allow this computer there.",
  );
  await expect.element(intro).toHaveFocus();
  await expect.element(dialog.getByLabelText("Code 4 7 2 9 1 5")).toHaveTextContent("472 915");
  await expect
    .element(dialog.getByRole("status"))
    .toHaveTextContent("Waiting for the other computer…");

  native.joinState.mockResolvedValue({ state: "joined", name: gave("Studio") });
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
  native.joinState.mockResolvedValue({ state: "old_version", name: gave("Studio") });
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
  native.status.mockResolvedValue(status({ clock_off_minutes: 7, keeper: gave("Studio") }));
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
        {
          id: "dev-air",
          name: gave("Air"),
          kind: "windows",
          last_seen: minutesAgo(1),
          local_only: false,
        },
        {
          id: "dev-iphone",
          name: gave("iPhone"),
          kind: "iphone",
          last_seen: minutesAgo(5),
          local_only: false,
        },
      ],
    }),
  );
  await render(SyncPage);
  await expect.element(page.getByText("Windows · Awake")).toBeVisible();
  await expect.element(page.getByText("iPhone · Last synced 5 minutes ago")).toBeVisible();
});

const other = (overrides: Partial<SyncOther> = {}): SyncOther => ({
  id: "o-1",
  name: gave("my-studio"),
  kind: "mac",
  state: "away",
  last_seen: null,
  via: null,
  first: false,
  ...overrides,
});

test("devices linked elsewhere say how they stand, and Remove takes them off every device", async () => {
  native.status.mockResolvedValue(
    status({
      devices: [],
      others: [
        other({ id: "o-1", name: gave("Studio"), state: "awake", last_seen: minutesAgo(1) }),
        other({ id: "o-2", name: gave("Air"), state: "away", last_seen: minutesAgo(5) }),
        other({ id: "o-3", name: null, kind: "linux" }),
        other({ id: "o-4", name: gave("Den"), kind: "windows", state: "removed" }),
        other({ id: "o-5", name: gave("Loft"), state: "sync_off" }),
        other({
          id: "o-6",
          name: gave("Sofa"),
          kind: "ipad",
          state: "through",
          via: gave("Studio"),
        }),
        other({ id: "o-7", name: gave("Attic"), state: "outdated" }),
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
  await expect
    .element(page.getByText("Mac · Attic runs an older ro. Update ro there."))
    .toBeVisible();
  await expect.element(page.getByText("No device is linked yet.")).not.toBeInTheDocument();

  await page.getByRole("button", { name: "Remove Den" }).click();
  const dialog = page.getByRole("dialog", { name: "Remove Den?" });
  await expect
    .element(dialog)
    .toHaveAccessibleDescription(
      "Windows · Den has never synced. It stops syncing with every device of yours. To add it again, link it again.",
    );
  await dialog.getByRole("button", { name: "Remove" }).click();
  expect(native.remove).toHaveBeenCalledWith("o-4");
  await expect.poll(() => notices.notice()?.text).toBe("Removed Den");
});

test("Remove asks with the device's name, and Cancel removes nothing", async () => {
  native.status.mockResolvedValue(
    status({
      devices: [
        {
          id: "dev-air",
          name: gave("my-air"),
          kind: "mac",
          last_seen: minutesAgo(1),
          local_only: false,
        },
      ],
    }),
  );
  await render(SyncPage);
  const remove = page.getByRole("button", { name: "Remove my-air" });
  (remove.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  const dialog = page.getByRole("dialog", { name: "Remove my-air?" });
  await expect
    .element(dialog)
    .toHaveAccessibleDescription(
      "Mac · my-air last synced 1 minute ago. It stops syncing with every device of yours. To add it again, link it again.",
    );
  // No boxes to tick, nothing kept: the dialog asks one thing.
  expect(dialog.element().querySelectorAll("input")).toHaveLength(0);
  await dialog.getByRole("button", { name: "Cancel" }).click();
  expect(native.remove).not.toHaveBeenCalled();
  await expect.element(remove).toHaveFocus();
});

test("each answer to a removal is said in words", async () => {
  native.status.mockResolvedValue(status({ devices: [], others: [other()] }));
  await render(SyncPage);

  native.remove.mockResolvedValue({ kind: "failed" });
  await page.getByRole("button", { name: "Remove my-studio" }).click();
  const dialog = page.getByRole("dialog", { name: "Remove my-studio?" });
  await dialog.getByRole("button", { name: "Remove" }).click();
  await expect
    .element(dialog.getByRole("alert"))
    .toHaveTextContent("The device was not removed. Try again.");

  native.remove.mockResolvedValue({ kind: "unknown" });
  await dialog.getByRole("button", { name: "Remove" }).click();
  await expect.poll(() => notices.notice()?.text).toBe("That device is no longer here.");
  await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();

  native.status.mockResolvedValue(
    status({ devices: [], others: [other()], first: true, first_name: null }),
  );
  native.remove.mockResolvedValue({ kind: "not_first" });
  await page.getByRole("button", { name: "Remove my-studio" }).click();
  await page
    .getByRole("dialog", { name: "Remove my-studio?" })
    .getByRole("button", { name: "Remove" })
    .click();
  await expect.poll(() => notices.notice()?.text).toBe("Remove it on your first computer.");
});

/** A computer that joined my-mac, the group's first computer. */
const joined = (overrides: Partial<SyncStatus> = {}) =>
  status({
    first: false,
    first_name: gave("my-mac"),
    hosts: false,
    keeper: gave("my-mac"),
    computer: { name: "my-air", chosen: true, kind: "mac" },
    devices: [],
    others: [
      other({
        id: "o-mac",
        name: gave("my-mac"),
        state: "awake",
        last_seen: minutesAgo(1),
        first: true,
      }),
      other({
        id: "o-phone",
        name: gave("my-phone"),
        kind: "iphone",
        state: "through",
        via: gave("my-mac"),
      }),
    ],
    ...overrides,
  });

test("a computer that joined another adds no device and says where that is done", async () => {
  native.status.mockResolvedValue(joined({ requests: [asking()] }));
  await render(SyncPage);
  await expect
    .element(page.getByText("Add and remove devices on my-mac, your first computer."))
    .toBeVisible();
  await expect.element(linkButton()).not.toBeInTheDocument();
  await expect.element(page.getByText("Waiting for your approval")).not.toBeInTheDocument();
  await expect
    .element(page.getByRole("switch", { name: "Keep what other devices remove" }))
    .not.toBeInTheDocument();
  await expect.element(page.getByText("Recently removed by sync")).not.toBeInTheDocument();
  // The first computer's row says so; the others say where they are removed.
  await expect.element(page.getByText("Mac · Your first computer · Awake")).toBeVisible();
  await expect.element(page.getByText("Remove it on my-mac.")).toBeVisible();
  expect(page.getByText("Remove it on my-mac.").elements()).toHaveLength(1);
  await expect.element(page.getByRole("button", { name: /^Remove /u })).not.toBeInTheDocument();
  // Join stays; Start over says it makes this computer the first of a new group.
  await expect.element(joinButton()).toBeEnabled();
  await expect
    .element(page.getByText("Make this computer the first of a new group, with only itself in it."))
    .toBeVisible();
});

test("with no name for the first computer, the words still say where to go", async () => {
  native.status.mockResolvedValue(joined({ first_name: null }));
  await render(SyncPage);
  await expect
    .element(page.getByText("Add and remove devices on your first computer."))
    .toBeVisible();
  await expect.element(page.getByText("Remove it on your first computer.")).toBeVisible();
});

test("this computer's own row offers Leave, which asks in plain words", async () => {
  native.status.mockResolvedValue(joined());
  await render(SyncPage);
  await expect.element(page.getByRole("heading", { name: "my-air", level: 3 })).toBeVisible();
  // The keyboard walks: Rename, Check again, the sync switch, then Leave.
  for (let stop = 0; stop < 4; stop += 1) await pressTab();
  const leave = page.getByRole("button", { name: "Leave the group" });
  await expect.element(leave).toHaveFocus();
  await expect.element(leave).toHaveTextContent("Leave");
  await userEvent.keyboard("{Enter}");
  const dialog = page.getByRole("dialog", { name: "Leave the group?" });
  await expect
    .element(dialog)
    .toHaveAccessibleDescription(
      "This computer stops syncing with your devices. To come back, link it again on my-mac. Its rooms and history stay on this computer. Devices linked to it stay linked to it.",
    );
  await dialog.getByRole("button", { name: "Cancel" }).click();
  expect(native.leave).not.toHaveBeenCalled();
  await expect.element(leave).toHaveFocus();

  native.status.mockResolvedValue(joined({ leaving: true }));
  await userEvent.keyboard("{Enter}");
  await page
    .getByRole("dialog", { name: "Leave the group?" })
    .getByRole("button", { name: "Leave" })
    .click();
  expect(native.leave).toHaveBeenCalledTimes(1);
  await expect.poll(() => notices.notice()?.text).toBe("This computer leaves once my-mac answers.");
  // While my-mac has not answered, the row says so and offers no second Leave.
  await expect
    .element(
      page.getByRole("status").filter({ hasText: "This computer leaves once my-mac answers." }),
    )
    .toBeVisible();
  await expect
    .element(page.getByRole("button", { name: "Leave the group" }))
    .not.toBeInTheDocument();
});

test("a leave that is not written says so and keeps the dialog", async () => {
  native.status.mockResolvedValue(joined());
  native.leave.mockResolvedValue(false);
  await render(SyncPage);
  await page.getByRole("button", { name: "Leave the group" }).click();
  const dialog = page.getByRole("dialog", { name: "Leave the group?" });
  await dialog.getByRole("button", { name: "Leave" }).click();
  await expect
    .element(dialog.getByRole("alert"))
    .toHaveTextContent("This computer did not leave. Try again.");
});

test("the first computer has no Leave and no own row", async () => {
  native.status.mockResolvedValue(status({ others: [other()] }));
  await render(SyncPage);
  await expect.element(page.getByRole("button", { name: "Remove my-studio" })).toBeVisible();
  await expect
    .element(page.getByRole("button", { name: "Leave the group" }))
    .not.toBeInTheDocument();
  await expect.element(page.getByText(/your first computer\./u)).not.toBeInTheDocument();
});

test("a device linked here stops syncing here, at once, after one question", async () => {
  native.status.mockResolvedValue(
    joined({
      devices: [
        {
          id: "dev-pad",
          name: gave("my-pad"),
          kind: "ipad",
          last_seen: minutesAgo(1),
          local_only: false,
        },
      ],
    }),
  );
  await render(SyncPage);
  await expect.element(page.getByText("Remove it on my-mac.").first()).toBeVisible();
  const stop = page.getByRole("button", { name: "Stop syncing here with my-pad" });
  await expect.element(stop).toHaveTextContent("Stop syncing here");
  (stop.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  const dialog = page.getByRole("dialog", { name: "Stop syncing with my-pad here?" });
  await expect
    .element(dialog)
    .toHaveAccessibleDescription(
      "my-pad stops syncing with this computer now. It stays in your group.",
    );
  native.status.mockResolvedValue(joined());
  await dialog.getByRole("button", { name: "Stop syncing here" }).click();
  expect(native.stopHere).toHaveBeenCalledWith("dev-pad");
  await expect.poll(() => notices.notice()?.text).toBe("Stopped syncing with my-pad here.");
  await expect.element(page.getByRole("heading", { name: "my-pad" })).not.toBeInTheDocument();
});

test("a device linked to this computer only says how to use it with the others", async () => {
  native.status.mockResolvedValue(
    joined({
      devices: [
        {
          id: "dev-pad",
          name: gave("my-pad"),
          kind: "ipad",
          last_seen: null,
          local_only: true,
        },
      ],
    }),
  );
  native.stopHere.mockResolvedValue(false);
  await render(SyncPage);
  await expect
    .element(
      page.getByText(
        "Linked to this computer only. Only this computer can stop it syncing. To use it with your other devices, add it on my-mac.",
      ),
    )
    .toBeVisible();
  await page.getByRole("button", { name: "Stop syncing here with my-pad" }).click();
  const dialog = page.getByRole("dialog", { name: "Stop syncing with my-pad here?" });
  await expect
    .element(dialog)
    .toHaveAccessibleDescription(
      "my-pad stops syncing with this computer now. To sync it again, link it again.",
    );
  await dialog.getByRole("button", { name: "Stop syncing here" }).click();
  // Nothing went: the device was gone already.
  await expect.poll(() => notices.notice()?.text).toBe("That device is no longer here.");
});

test("a stop that fails says so in the dialog", async () => {
  native.status.mockResolvedValue(
    joined({
      devices: [
        {
          id: "dev-pad",
          name: gave("my-pad"),
          kind: "ipad",
          last_seen: null,
          local_only: false,
        },
      ],
    }),
  );
  native.stopHere.mockRejectedValue(new Error("no"));
  await render(SyncPage);
  await page.getByRole("button", { name: "Stop syncing here with my-pad" }).click();
  const dialog = page.getByRole("dialog", { name: "Stop syncing with my-pad here?" });
  await dialog.getByRole("button", { name: "Stop syncing here" }).click();
  await expect
    .element(dialog.getByRole("alert"))
    .toHaveTextContent("Syncing did not stop. Try again.");
});

test("a link the first computer must make is refused in words", async () => {
  native.start.mockResolvedValue({ kind: "refused", reason: "not_first" } satisfies SyncLinkStart);
  native.status.mockResolvedValue(status({ first_name: gave("my-mac") }));
  await render(SyncPage);
  await linkButton().click();
  await page.getByRole("button", { name: "Show code" }).click();
  await expect
    .element(page.getByRole("alert"))
    .toHaveTextContent("Add and remove devices on my-mac, your first computer.");
});

test("a full group turns adding off and says how to make room", async () => {
  native.status.mockResolvedValue(status({ group_full: true }));
  await render(SyncPage);
  await expect.element(linkButton()).toBeDisabled();
  await expect
    .element(page.getByText("This group has had 256 devices. Start over to make room."))
    .toBeVisible();
});

test("a full group the Mac finds on the way is said in the dialog", async () => {
  native.start.mockResolvedValue({ kind: "refused", reason: "group_full" } satisfies SyncLinkStart);
  await render(SyncPage);
  await linkButton().click();
  await page.getByRole("button", { name: "Show code" }).click();
  await expect
    .element(page.getByRole("alert"))
    .toHaveTextContent("This group has had 256 devices. Start over to make room.");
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

const gone = (overrides: Partial<SyncGone> = {}): SyncGone => ({
  id: "g-1",
  name: gave("my-air"),
  kind: "mac",
  left: true,
  at: day(new Date().getFullYear(), 3, 2),
  ...overrides,
});

test("devices that left or were removed are a plain list, in words, with no buttons", async () => {
  const thisYear = new Date().getFullYear();
  const march = day(thisYear, 3, 2);
  const old = day(thisYear - 1, 7, 9);
  native.status.mockResolvedValue(
    status({
      gone: [
        gone({ id: "g-1", name: gave("my-air"), left: true, at: march }),
        gone({ id: "g-2", name: claims("my-phone"), kind: "iphone", left: false, at: old }),
        gone({ id: "g-3", name: gave("Box"), kind: null, left: false, at: null }),
        gone({ id: "g-4", name: null, kind: "ipad", left: true, at: null }),
      ],
    }),
  );
  await render(SyncPage);
  const list = page.getByRole("list", { name: "Devices that left or were removed" });
  await expect.element(list).toBeVisible();
  const rows = list.getByRole("listitem");
  const texts = rows.elements().map((row) => row.textContent?.replace(/\s+/gu, " ").trim());
  expect(texts).toEqual([
    `my-air Mac · Left on ${dayText(march)}`,
    `calls itself “my-phone” iPhone · Removed on ${dayText(old, true)}`,
    "Box Kind not known · Removed",
    "iPad Left",
  ]);
  expect(list.element().querySelectorAll("button, a, input")).toHaveLength(0);
  await expect.element(page.getByText("To add it again, link it again.")).toBeVisible();
});

test("with no device gone, the list is not shown", async () => {
  await render(SyncPage);
  await expect.element(page.getByRole("heading", { name: "Your devices", level: 2 })).toBeVisible();
  await expect.element(page.getByText("Devices that left or were removed")).not.toBeInTheDocument();
});

const START_OVER =
  "Start over makes a new group with only this computer in it. Every other device stops syncing with this computer until you add it again. Your rooms and history stay on this computer.";

test("Start over asks in plain words, then makes a new group and reads the page again", async () => {
  native.status.mockResolvedValue(status({ others: [other()] }));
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

const START_OVER_OTHER =
  "Start over makes this computer the first of a new group, with only itself in it. Every other device stops syncing with this computer until you add it again here. Your rooms and history stay on this computer.";

test("on a computer that follows another's rooms, Start over says the rooms stay", async () => {
  native.status.mockResolvedValue(joined());
  native.rooms.mockResolvedValue({ ...noRooms(), offered: true, on: true, keeper: gave("my-mac") });
  await render(SyncPage);
  await page.getByRole("button", { name: "Start over" }).click();
  await expect
    .element(page.getByRole("dialog", { name: "Start over?" }))
    .toHaveAccessibleDescription(
      `${START_OVER_OTHER} The rooms from my-mac stay here as your own.`,
    );
});

test("a computer that only could follow, or does not, hears no word about rooms", async () => {
  native.status.mockResolvedValue(joined());
  native.rooms.mockResolvedValue({
    ...noRooms(),
    offered: true,
    on: false,
    keeper: gave("my-mac"),
  });
  await render(SyncPage);
  await page.getByRole("button", { name: "Start over" }).click();
  await expect
    .element(page.getByRole("dialog", { name: "Start over?" }))
    .toHaveAccessibleDescription(START_OVER_OTHER);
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

test("computers with no first computer are told, in words, how to make one", async () => {
  native.status.mockResolvedValue(
    status({
      no_first: true,
      first: false,
      devices: [],
      others: [other({ id: "o-1", name: gave("my-air"), kind: "mac", state: "awake" })],
    }),
  );
  await render(SyncPage);
  const said = page.getByText(
    "These computers have no first computer. Press Start over on the one that should be first, then add the others there.",
  );
  await expect.element(said).toBeVisible();
  await expect.element(said).toHaveAttribute("role", "status");
  // The one way out is here, and nothing points at a first computer.
  await expect.element(page.getByRole("button", { name: "Start over" })).toBeVisible();
  await expect.element(page.getByText(/on your first computer/u)).not.toBeInTheDocument();
  await expect
    .element(page.getByRole("button", { name: "Leave the group" }))
    .not.toBeInTheDocument();
});

test("a group an older ro moved is said, also on the computer that was first", async () => {
  for (const first of [true, false]) {
    native.status.mockResolvedValue(
      status({
        moved_by_older: true,
        first,
        others: [other({ id: "o-1", name: gave("my-air"), kind: "mac", state: "awake" })],
      }),
    );
    const { unmount } = await render(SyncPage);
    const said = page.getByText(
      "This group was moved by an older ro. Press Start over on the computer that should be first, then add the others again.",
    );
    await expect.element(said).toBeVisible();
    await expect.element(said).toHaveAttribute("role", "status");
    await expect.element(page.getByRole("button", { name: "Start over" })).toBeVisible();
    await expect.element(page.getByText(/on your first computer/u)).not.toBeInTheDocument();
    await unmount();
  }
});

test("a computer that looks for the new first computer says so by name", async () => {
  for (const [name, words] of [
    [
      gave("my-laptop"),
      "my-laptop is your first computer now. This computer is looking for it and links to it by itself when both are on.",
    ],
    [
      null,
      "Another computer is your first computer now. This computer is looking for it and links to it by itself when both are on.",
    ],
  ] as const) {
    native.status.mockResolvedValue(
      status({ first: false, first_name: name, looks_for_first: true }),
    );
    const { unmount } = await render(SyncPage);
    const said = page.getByText(words);
    await expect.element(said).toBeVisible();
    await expect.element(said).toHaveAttribute("role", "status");
    await unmount();
  }
});

test("a computer that looks for more than a day says what else to do", async () => {
  for (const [name, words] of [
    [
      gave("my-laptop"),
      "Still looking after a day. Unlink this device and link it again on my-laptop. Start over unlinks it.",
    ],
    [
      null,
      "Still looking after a day. Unlink this device and link it again on your first computer. Start over unlinks it.",
    ],
  ] as const) {
    for (const long of [false, true]) {
      native.status.mockResolvedValue(
        status({ first: false, first_name: name, looks_for_first: true, looks_long: long }),
      );
      const { unmount } = await render(SyncPage);
      await expect.element(page.getByText(/is looking for it/u)).toBeVisible();
      const hint = page.getByText(words);
      if (long) {
        await expect.element(hint).toBeVisible();
        await expect.element(hint).toHaveAttribute("role", "status");
      } else await expect.element(hint).not.toBeInTheDocument();
      await unmount();
    }
  }
});

test("a name a device gave itself is said as its claim, also for the computer that keeps the rooms", async () => {
  native.status.mockResolvedValue(
    status({
      devices: [],
      keeper: claims("Studio"),
      others: [other({ id: "o-1", name: claims("Den") }), other({ id: "o-2", name: gave("Loft") })],
    }),
  );
  await render(SyncPage);
  await expect.element(page.getByRole("heading", { name: "calls itself “Den”" })).toBeVisible();
  await expect.element(page.getByRole("heading", { name: "Loft", exact: true })).toBeVisible();
  await expect
    .element(
      page.getByText(
        "“Studio” (calls itself so) keeps your rooms. Your phones and tablets get rooms and tabs from it.",
      ),
    )
    .toBeVisible();
});

test("Remove says when the device last synced, or that it never did", async () => {
  native.status.mockResolvedValue(
    status({
      devices: [
        {
          id: "dev-air",
          name: gave("my-air"),
          kind: "mac",
          last_seen: minutesAgo(5),
          local_only: false,
        },
      ],
      others: [other({ id: "o-4", name: gave("Den"), kind: "windows" })],
    }),
  );
  await render(SyncPage);
  await page.getByRole("button", { name: "Remove my-air" }).click();
  await expect
    .element(page.getByRole("dialog", { name: "Remove my-air?" }))
    .toHaveAccessibleDescription(
      "Mac · my-air last synced 5 minutes ago. It stops syncing with every device of yours. To add it again, link it again.",
    );
  await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click();
  await page.getByRole("button", { name: "Remove Den" }).click();
  await expect
    .element(page.getByRole("dialog", { name: "Remove Den?" }))
    .toHaveAccessibleDescription(
      "Windows · Den has never synced. It stops syncing with every device of yours. To add it again, link it again.",
    );
});

test("two devices that show one name are told apart, in the list and in the question", async () => {
  const phone = {
    id: "dev-old",
    name: gave("my-phone"),
    kind: "iphone",
    last_seen: minutesAgo(5),
    local_only: false,
  };
  const renamed = {
    ...phone,
    id: "dev-new",
    name: claims("my-phone"),
    kind: "ipad",
    last_seen: null,
  };
  native.status.mockResolvedValue(status({ devices: [phone, renamed] }));
  await render(SyncPage);
  await expect.element(page.getByRole("heading", { name: "my-phone", exact: true })).toBeVisible();
  await expect
    .element(page.getByRole("heading", { name: "calls itself “my-phone”" }))
    .toBeVisible();
  await page.getByRole("button", { name: "Remove “my-phone” (calls itself so)" }).click();
  const dialog = page.getByRole("dialog", {
    name: "Remove “my-phone” (calls itself so)?",
  });
  await expect
    .element(dialog)
    .toHaveAccessibleDescription(
      "iPad · “my-phone” (calls itself so) has never synced. It stops syncing with every device of yours. To add it again, link it again.",
    );
  native.remove.mockResolvedValueOnce({ kind: "done" });
  await dialog.getByRole("button", { name: "Remove" }).click();
  expect(native.remove).toHaveBeenCalledWith("dev-new");
});

test.each([
  ["waiting", "This computer waits for the first answer from the computer it joined."],
  [
    "never",
    "This computer joined another one more than ten minutes ago and has not heard back. Check that the other one is on and on Tailscale. If that does not help, press Start over, then join again with a new link.",
  ],
] as const)(
  "with no first answer (%s) no Leave is offered, and the words say what helps",
  async (first_answer, text) => {
    native.status.mockResolvedValue(joined({ first_answer, first_name: null, others: [] }));
    await render(SyncPage);
    await expect.element(page.getByText(text)).toHaveAttribute("role", "status");
    await expect
      .element(page.getByRole("button", { name: "Leave the group" }))
      .not.toBeInTheDocument();
    await expect.element(page.getByRole("button", { name: "Start over" })).toBeVisible();
    await expect.element(page.getByText(/on your first computer/u)).not.toBeInTheDocument();
  },
);

test("joining while in a group says to leave it first, with no way through", async () => {
  native.joinStart.mockResolvedValueOnce({
    kind: "leave_first",
    first_name: gave("my-mac"),
    leaving: false,
  });
  await render(SyncPage);
  await joinButton().click();
  await page.getByRole("textbox", { name: "Link from your other computer" }).fill(LINK);
  await page.getByRole("dialog").getByRole("button", { name: "Join", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "This computer is already in a group" });
  const said = dialog.getByText(
    "It is in the group of my-mac. Leave that group first, then join with the link. If my-mac no longer answers, press Start over.",
  );
  await expect.element(said).toHaveFocus();
  await expect.element(dialog.getByRole("button", { name: /^Join/u })).not.toBeInTheDocument();
  await dialog.getByRole("button", { name: "Done" }).click();
  await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  expect(native.joinStart).toHaveBeenCalledTimes(1);
  expect(native.joinCancel).not.toHaveBeenCalled();
});

test("a phone that asks to link names the device of its kind already here, and when it synced", async () => {
  native.status.mockResolvedValue(
    status({
      devices: [
        {
          id: "dev-pad",
          name: gave("my-pad"),
          kind: "ipad",
          last_seen: minutesAgo(5),
          local_only: false,
        },
      ],
      requests: [asking({ id: "dev-new", name: "New iPad", model: "iPad" })],
    }),
  );
  await render(SyncPage);
  await expect
    .element(page.getByText("my-pad is also here, last synced 5 minutes ago."))
    .toBeVisible();
});

test("a phone of a kind not here yet gets no such line", async () => {
  native.status.mockResolvedValue(
    status({ requests: [asking({ id: "dev-new", name: "New iPad", model: "iPad" })] }),
  );
  await render(SyncPage);
  await expect.element(page.getByRole("heading", { name: "New iPad" })).toBeVisible();
  await expect.element(page.getByText(/is also here/u)).not.toBeInTheDocument();
});

const endsGroup: SyncJoinStart = {
  kind: "ends_group",
  devices: [
    { id: "o-pad", name: gave("my-pad"), kind: "ipad" },
    { id: "o-air", name: claims("my-air"), kind: "mac" },
    { id: "o-new", name: null, kind: null },
  ],
};

test("joining from the first computer of a group asks first, and Cancel sends nothing more", async () => {
  native.joinStart.mockResolvedValueOnce(endsGroup);
  await render(SyncPage);
  // From the keyboard, so the opener holds focus as it would in the app.
  (joinButton().element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  await page.getByRole("textbox", { name: "Link from your other computer" }).fill(LINK);
  await page.getByRole("dialog").getByRole("button", { name: "Join", exact: true }).click();
  expect(native.joinStart).toHaveBeenCalledWith(LINK, []);
  const dialog = page.getByRole("dialog", { name: "Join and end your group?" });
  await expect.element(dialog).toBeVisible();
  await expect
    .element(dialog)
    .toHaveAccessibleDescription(
      "This ends your group: my-pad, “my-air” (calls itself so), and a device stop syncing with this computer. They must be added again on the computer you join.",
    );
  const cancel = dialog.getByRole("button", { name: "Cancel" });
  await expect.element(cancel).toHaveFocus();
  await expect
    .element(dialog.getByRole("button", { name: "Join and end the group" }))
    .toBeVisible();
  await userEvent.keyboard("{Enter}");
  await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
  expect(native.joinStart).toHaveBeenCalledTimes(1);
  expect(native.joinCancel).not.toHaveBeenCalled();
  await expect.element(joinButton()).toHaveFocus();
});

test("agreeing to end the group joins as usual", async () => {
  native.joinStart.mockResolvedValueOnce({
    kind: "ends_group",
    devices: [{ id: "o-pad", name: gave("my-pad"), kind: "ipad" }],
  });
  await render(SyncPage);
  await joinButton().click();
  await page.getByRole("textbox", { name: "Link from your other computer" }).fill(LINK);
  await page.getByRole("dialog").getByRole("button", { name: "Join", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Join and end your group?" });
  await expect
    .element(dialog)
    .toHaveAccessibleDescription(
      "This ends your group: my-pad stops syncing with this computer. It must be added again on the computer you join.",
    );
  // Keyboard: Tab goes from Cancel to the button that ends the group.
  await pressTab();
  const confirm = dialog.getByRole("button", { name: "Join and end the group" });
  await expect.element(confirm).toHaveFocus();
  await userEvent.keyboard("{Enter}");
  expect(native.joinStart).toHaveBeenLastCalledWith(LINK, ["o-pad"]);
  await expect.element(page.getByLabelText("Code 4 7 2 9 1 5")).toBeVisible();
});

test("a group that changed while the request waits is asked about again before anything ends", async () => {
  native.joinState.mockResolvedValue({
    state: "ends_group",
    devices: [
      { id: "o-pad", name: gave("my-pad"), kind: "ipad" },
      { id: "o-new", name: claims("my-air"), kind: "mac" },
    ],
  } satisfies SyncJoinState);
  native.joinAgree.mockResolvedValue(true);
  await render(SyncPage);
  await joinButton().click();
  await page.getByRole("textbox", { name: "Link from your other computer" }).fill(LINK);
  await page.getByRole("dialog").getByRole("button", { name: "Join", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Join and end your group?" });
  await expect
    .element(dialog)
    .toHaveAccessibleDescription(
      "This ends your group: my-pad and “my-air” (calls itself so) stop syncing with this computer. They must be added again on the computer you join.",
    );
  await expect
    .element(dialog.getByRole("alert"))
    .toHaveTextContent("Your group changed since you agreed. Check the devices again.");
  await expect.element(dialog.getByRole("button", { name: "Cancel" })).toHaveFocus();
  expect(native.joinAgree).not.toHaveBeenCalled();
  native.joinState.mockResolvedValue({ state: "waiting" } satisfies SyncJoinState);
  await dialog.getByRole("button", { name: "Join and end the group" }).click();
  expect(native.joinAgree).toHaveBeenCalledWith("join-1", ["o-pad", "o-new"]);
  await expect.element(page.getByLabelText("Code 4 7 2 9 1 5")).toBeVisible();
  // Closing now still withdraws the request.
  native.joinCancel.mockClear();
  await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click();
  await expect.poll(() => native.joinCancel.mock.calls).toEqual([["join-1"]]);
});

test("the question before syncing stops here marks a name the device gave itself", async () => {
  native.status.mockResolvedValue(
    joined({
      devices: [
        {
          id: "dev-pad",
          name: claims("my-pad"),
          kind: "ipad",
          last_seen: null,
          local_only: false,
        },
      ],
    }),
  );
  await render(SyncPage);
  const name = "“my-pad” (calls itself so)";
  await page.getByRole("button", { name: `Stop syncing here with ${name}` }).click();
  await expect
    .element(page.getByRole("dialog", { name: `Stop syncing with ${name} here?` }))
    .toHaveAccessibleDescription(
      `${name} stops syncing with this computer now. It stays in your group.`,
    );
});

test("a computer that turned this one away without its first computer's word only could not sync", async () => {
  native.status.mockResolvedValue(
    joined({
      others: [other({ id: "o-mac", name: gave("my-mac"), state: "not_synced", first: true })],
    }),
  );
  await render(SyncPage);
  await expect.element(page.getByText(/Could not sync with my-mac\./u)).toBeVisible();
  await expect.element(page.getByText(/no longer lets this computer in/u)).not.toBeInTheDocument();
  await expect.element(page.getByRole("button", { name: "Leave the group" })).toBeVisible();
});
