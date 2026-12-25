import { gave } from "$shared/lib/tests/names";
import { afterEach, expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page } from "vitest/browser";
import type { SyncOwnRoom, SyncRooms, SyncShare } from "$shared/ipc/bindings";
import { pressTab } from "$shared/testing/keyboard";
import RoomsGroup from "../components/sync/RoomsGroup.svelte";

const native = vi.hoisted(() => ({
  rooms: vi.fn<() => Promise<SyncRooms>>(),
  use: vi.fn<(on: boolean) => Promise<SyncRooms>>(),
  share: vi.fn<(room: string) => Promise<SyncShare>>(),
  modal: vi.fn(async (_open: boolean) => {}),
}));

vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings({
    syncRooms: native.rooms,
    syncRoomsUse: native.use,
    syncRoomsShare: native.share,
    chromeModal: native.modal,
  });
});

const desk: SyncOwnRoom = { id: "desk", name: "Desk", pages: 3, share: null, sign_ins: null };
const garden: SyncOwnRoom = { id: "garden", name: "Garden", pages: 1, share: null, sign_ins: null };

const rooms = (overrides: Partial<SyncRooms> = {}): SyncRooms => ({
  offered: true,
  keeper: gave("my-mac"),
  on: false,
  pending: 0,
  reach: null,
  last_ok: null,
  own: [desk, garden],
  claimed: false,
  claimed_by: null,
  pages_only_here: 0,
  phones: 0,
  ...overrides,
});

afterEach(() => {
  native.rooms.mockReset();
  native.use.mockReset();
  native.share.mockReset();
});

test("a computer that joined none, or keeps the rooms itself, shows nothing", async () => {
  native.rooms.mockResolvedValue({ ...rooms(), offered: false, keeper: null, own: [] });
  const screen = await render(RoomsGroup);
  await expect.poll(() => native.rooms.mock.calls.length).toBe(1);
  expect(screen.container.textContent?.trim()).toBe("");
});

test("using the keeper's rooms is a choice, asked once in plain words", async () => {
  native.rooms.mockResolvedValue(rooms());
  await render(RoomsGroup);
  await expect
    .element(
      page.getByText(
        "This computer keeps its own rooms. It can show the rooms my-mac keeps instead, next to its own.",
      ),
    )
    .toBeVisible();
  const use = page.getByRole("button", { name: "Use my-mac’s rooms on this computer" });
  await pressTab();
  await expect.element(use).toHaveFocus();
  await userPress();
  const dialog = page.getByRole("dialog", { name: "Use my-mac’s rooms on this computer?" });
  await expect.element(dialog).toBeVisible();
  await expect
    .element(
      dialog.getByText(
        "This computer shows the rooms my-mac keeps. Your 2 rooms here stay on this computer; you can share them next.",
      ),
    )
    .toBeVisible();
  await expect
    .element(
      dialog.getByText(
        "What you change in those rooms goes to my-mac. While it sleeps, your changes wait here. Open tabs and sign-ins stay on each computer.",
      ),
    )
    .toBeVisible();
  // Cancel changes nothing.
  await dialog.getByRole("button", { name: "Cancel" }).click();
  expect(native.use).not.toHaveBeenCalled();
  await expect.element(use).toHaveFocus();

  native.use.mockResolvedValueOnce(rooms({ on: true, reach: "unknown", own: [desk, garden] }));
  await use.click();
  await page.getByRole("button", { name: "Use my-mac’s rooms", exact: true }).click();
  expect(native.use).toHaveBeenCalledWith(true);
  await expect.element(page.getByText("Getting the rooms from my-mac…")).toBeVisible();
  await expect
    .element(page.getByRole("button", { name: "Stop using my-mac’s rooms" }))
    .toHaveFocus();
});

test("how changes stand is said in words, never by colour alone", async () => {
  const cases: [Partial<SyncRooms>, string][] = [
    [{ reach: "ok", pending: 0 }, "This computer shows the rooms my-mac keeps."],
    [{ reach: "ok", pending: 1 }, "1 change goes to my-mac soon."],
    [{ reach: "unreachable", pending: 3 }, "my-mac is asleep or offline. 3 changes wait here."],
    [{ reach: "unreachable", pending: 1 }, "my-mac is asleep or offline. 1 change waits here."],
    [
      { reach: "unreachable", pending: 0 },
      "my-mac is asleep or offline. Changes you make wait here.",
    ],
    [{ reach: "refused" }, "Could not sync with my-mac. Changes wait here."],
    [{ reach: "sync_off" }, "Sync is off on my-mac. Changes wait here."],
    [{ reach: "too_old" }, "my-mac runs an older ro. Update it to use its rooms here."],
  ];
  for (const [overrides, words] of cases) {
    native.rooms.mockResolvedValue(rooms({ on: true, ...overrides }));
    const screen = await render(RoomsGroup);
    await expect.element(page.getByText(words)).toBeVisible();
    screen.unmount();
  }
});

test("rooms from this computer are shared one by one, by keyboard too", async () => {
  native.rooms.mockResolvedValue(rooms({ on: true, reach: "ok" }));
  await render(RoomsGroup);
  const list = page.getByRole("list", { name: "Rooms from this computer" });
  await expect.element(list).toBeVisible();
  await expect.element(list.getByText("3 pages")).toBeVisible();
  await expect.element(list.getByText("1 page", { exact: true })).toBeVisible();

  await pressTab();
  await expect
    .element(page.getByRole("button", { name: "Stop using my-mac’s rooms" }))
    .toHaveFocus();
  await pressTab();
  const shareDesk = list.getByRole("button", { name: "Share Desk with my-mac" });
  await expect.element(shareDesk).toHaveFocus();

  native.share.mockResolvedValueOnce({
    kind: "sent",
    rooms: rooms({
      on: true,
      reach: "ok",
      pending: 1,
      own: [{ ...desk, share: "waiting" }, garden],
    }),
  });
  await userPress();
  expect(native.share).toHaveBeenCalledWith("desk");
  await expect.element(page.getByText("Sharing Desk with my-mac.")).toBeInTheDocument();
  await expect
    .element(list.getByText("3 pages. Waiting for my-mac. The room stays here until then."))
    .toHaveFocus();
  await expect.element(shareDesk).not.toBeInTheDocument();

  // The keeper took it: the room leaves the list, and that is said.
  native.rooms.mockResolvedValue(rooms({ on: true, reach: "ok", own: [garden] }));
  window.dispatchEvent(new Event("focus"));
  await expect.element(page.getByText("Desk is now one of my-mac’s rooms.")).toBeInTheDocument();

  // One the keeper cannot take says why, and stays.
  native.share.mockResolvedValueOnce({ kind: "refused", reason: "full" });
  await list.getByRole("button", { name: "Share Garden with my-mac" }).click();
  await expect
    .element(
      page
        .getByRole("alert")
        .getByText("Garden was not shared. my-mac has too many rooms, or too many changes wait."),
    )
    .toBeVisible();
});

test("stopping says what stays where, and what still waits", async () => {
  native.rooms.mockResolvedValue(rooms({ on: true, reach: "unreachable", pending: 2 }));
  await render(RoomsGroup);
  await page.getByRole("button", { name: "Stop using my-mac’s rooms" }).click();
  const dialog = page.getByRole("dialog", { name: "Stop using my-mac’s rooms?" });
  await expect
    .element(
      dialog.getByText(
        "This computer shows only its own rooms again. my-mac’s rooms stay on my-mac. Tabs you have open in them move to your first room here.",
      ),
    )
    .toBeVisible();
  await expect
    .element(
      dialog.getByText(
        "2 changes have not reached my-mac. They stay here and go when you use its rooms again.",
      ),
    )
    .toBeVisible();
  native.use.mockResolvedValueOnce(rooms({ on: false }));
  await dialog.getByRole("button", { name: "Stop using" }).click();
  expect(native.use).toHaveBeenCalledWith(false);
  await expect
    .element(page.getByRole("button", { name: "Use my-mac’s rooms on this computer" }))
    .toHaveFocus();
});

async function userPress() {
  const { userEvent } = await import("vitest/browser");
  await userEvent.keyboard("{Enter}");
}

test("another computer that says it keeps the rooms is named, and nothing moves by itself", async () => {
  native.rooms.mockResolvedValue(
    rooms({ on: true, reach: "ok", claimed: true, claimed_by: gave("my-studio") }),
  );
  const screen = await render(RoomsGroup);
  await expect
    .element(page.getByRole("status"))
    .toHaveTextContent(
      "Your first computer now says that my-studio keeps the rooms. This computer still follows my-mac.",
    );
  // Still the keeper's rooms; no button offers the other computer.
  await expect.element(page.getByText("This computer shows the rooms my-mac keeps.")).toBeVisible();
  await expect
    .element(page.getByRole("button", { name: "Stop using my-mac’s rooms" }))
    .toBeVisible();
  expect(native.use).not.toHaveBeenCalled();
  screen.unmount();

  native.rooms.mockResolvedValue(rooms({ on: true, reach: "ok", claimed: true }));
  await render(RoomsGroup);
  await expect
    .element(page.getByRole("status"))
    .toHaveTextContent(
      "Your first computer now says that another computer keeps the rooms. This computer still follows my-mac.",
    );
});

test("with no claim the status says nothing", async () => {
  native.rooms.mockResolvedValue(rooms({ on: true, reach: "ok" }));
  await render(RoomsGroup);
  await expect.element(page.getByText("This computer shows the rooms my-mac keeps.")).toBeVisible();
  await expect.element(page.getByRole("status")).toHaveTextContent("");
});

test("turning it on says that the phones linked here show the keeper's rooms too", async () => {
  native.rooms.mockResolvedValue(rooms({ phones: 2 }));
  const screen = await render(RoomsGroup);
  await page.getByRole("button", { name: "Use my-mac’s rooms on this computer" }).click();
  const dialog = page.getByRole("dialog", { name: "Use my-mac’s rooms on this computer?" });
  await expect
    .element(
      dialog.getByText(
        "The 2 phones and tablets linked to this computer then show my-mac’s rooms too.",
      ),
    )
    .toBeVisible();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  screen.unmount();

  native.rooms.mockResolvedValue(rooms({ phones: 1 }));
  const one = await render(RoomsGroup);
  await page.getByRole("button", { name: "Use my-mac’s rooms on this computer" }).click();
  await expect
    .element(
      page.getByText("The phone or tablet linked to this computer then shows my-mac’s rooms too."),
    )
    .toBeVisible();
  await page.getByRole("button", { name: "Cancel" }).click();
  one.unmount();

  // No phone here: nothing is said of phones.
  native.rooms.mockResolvedValue(rooms());
  await render(RoomsGroup);
  await page.getByRole("button", { name: "Use my-mac’s rooms on this computer" }).click();
  await expect.element(page.getByRole("dialog")).toBeVisible();
  await expect.element(page.getByText(/linked to this computer/u)).not.toBeInTheDocument();
});

test("a room that uses a sign-in set says what happens to its sign-ins before it is shared", async () => {
  const work = { ...desk, sign_ins: "Work" };
  native.rooms.mockResolvedValue(rooms({ on: true, reach: "ok", own: [work, garden] }));
  await render(RoomsGroup);
  const shareDesk = page.getByRole("button", { name: "Share Desk with my-mac" });
  await pressTab();
  await pressTab();
  await expect.element(shareDesk).toHaveFocus();
  await userPress();
  const dialog = page.getByRole("dialog", { name: "Share Desk with my-mac?" });
  await expect
    .element(
      dialog.getByText(
        "Desk uses the sign-ins “Work”. Sign-ins never leave a computer. The shared room gets a new set named “Work”, so it starts signed out, here and on my-mac.",
      ),
    )
    .toBeVisible();
  expect(native.share).not.toHaveBeenCalled();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  expect(native.share).not.toHaveBeenCalled();
  await expect.element(shareDesk).toHaveFocus();

  native.share.mockResolvedValueOnce({
    kind: "sent",
    rooms: rooms({ on: true, reach: "ok", own: [{ ...work, share: "waiting" }, garden] }),
  });
  await userPress();
  await page.getByRole("button", { name: "Share", exact: true }).click();
  expect(native.share).toHaveBeenCalledWith("desk");
  await expect.element(page.getByText("Sharing Desk with my-mac.")).toBeInTheDocument();

  // A room with no set is shared at once, as before.
  native.share.mockResolvedValueOnce({ kind: "refused", reason: "failed" });
  await page.getByRole("button", { name: "Share Garden with my-mac" }).click();
  expect(native.share).toHaveBeenLastCalledWith("garden");
  await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
});

test("stopping with no room of its own says the keeper's rooms stay here as its own", async () => {
  native.rooms.mockResolvedValue(rooms({ on: true, reach: "unreachable", pending: 2, own: [] }));
  await render(RoomsGroup);
  await page.getByRole("button", { name: "Stop using my-mac’s rooms" }).click();
  const dialog = page.getByRole("dialog", { name: "Stop using my-mac’s rooms?" });
  await expect
    .element(
      dialog.getByText(
        "This computer has no rooms of its own, so my-mac’s rooms stay here as its own. Changes to them no longer go to my-mac. If you use its rooms again, you get them as my-mac keeps them.",
      ),
    )
    .toBeVisible();
  await expect
    .element(
      dialog.getByText("2 changes have not reached my-mac. They stay only on this computer."),
    )
    .toBeVisible();
  await expect.element(dialog.getByText(/move to your first room/u)).not.toBeInTheDocument();
  native.use.mockResolvedValueOnce(rooms({ on: false, own: [desk] }));
  await dialog.getByRole("button", { name: "Stop using" }).click();
  expect(native.use).toHaveBeenCalledWith(false);
});

test("pages only this computer keeps in the keeper's rooms are named, and where they go", async () => {
  native.rooms.mockResolvedValue(rooms({ on: true, reach: "ok", pages_only_here: 2 }));
  await render(RoomsGroup);
  await expect
    .element(
      page.getByText(
        "2 pages stay only on this computer. Only web pages can be kept in a room that my-mac keeps.",
      ),
    )
    .toBeVisible();
  await page.getByRole("button", { name: "Stop using my-mac’s rooms" }).click();
  await expect
    .element(
      page
        .getByRole("dialog")
        .getByText("Pages that only this computer keeps open in your first room here."),
    )
    .toBeVisible();
});
