import { gave } from "$shared/lib/tests/names";
import { afterEach, expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page, userEvent } from "vitest/browser";
import type { AgentComputer, AgentFallback, RoomAgentWork } from "$shared/ipc/bindings";
import { pressTab } from "$shared/testing/keyboard";
import AgentWorkFields from "../components/AgentWorkFields.svelte";

const native = vi.hoisted(() => ({
  room: vi.fn<(space: string) => Promise<RoomAgentWork | null>>(),
  setRoom:
    vi.fn<
      (space: string, runner: string, fallback: AgentFallback) => Promise<RoomAgentWork | null>
    >(),
  setRoomKeys: vi.fn<(space: string, set: string | null) => Promise<RoomAgentWork | null>>(),
}));
vi.mock("$domain/agent-work", async (original) => ({
  ...(await original<typeof import("$domain/agent-work")>()),
  agentWork: { room: native.room, setRoom: native.setRoom, setRoomKeys: native.setRoomKeys },
}));

const mac: AgentComputer = {
  id: "mac",
  name: gave("my-mac"),
  kind: "mac",
  state: "this_computer",
  allowed: false,
  first: false,
};
const air: AgentComputer = {
  id: "air",
  name: gave("my-air"),
  kind: "mac",
  state: "awake",
  allowed: true,
  first: true,
};
const mini: AgentComputer = {
  id: "mini",
  name: gave("my-mini"),
  kind: "linux",
  state: "off",
  allowed: false,
  first: false,
};

function room(overrides: Partial<RoomAgentWork> = {}): RoomAgentWork {
  return {
    computers: [mac, air, mini],
    runner: null,
    fallback: { kind: "usual" },
    now: { kind: "here" },
    suggestion: null,
    failed: false,
    full: false,
    key_set: null,
    keys_ended: null,
    keys_suggestion: null,
    key_sets: [],
    rooms_full: null,
    ...overrides,
  };
}

afterEach(() => {
  native.room.mockReset();
  native.setRoom.mockReset();
  native.setRoomKeys.mockReset();
});

test("with one computer nothing about agent work shows", async () => {
  native.room.mockResolvedValue(room({ computers: [mac] }));
  const screen = await render(AgentWorkFields, { space: "work", fresh: true });
  await expect.poll(() => native.room.mock.calls).toEqual([["work"]]);
  expect(screen.container.textContent?.trim()).toBe("");
  await expect.element(page.getByRole("radio")).not.toBeInTheDocument();
});

test("runs on: each computer in words, the choice kept at once, the line under it says where", async () => {
  native.room.mockResolvedValue(room());
  native.setRoom.mockResolvedValue(
    room({
      runner: "air",
      now: { kind: "on", device: "air", passed: [] },
    }),
  );
  await render(AgentWorkFields, { space: "work" });
  await expect.element(page.getByRole("heading", { name: "Agent work" })).toBeVisible();
  const runsOn = page.getByRole("group", { name: "Runs on" });
  const here = runsOn.getByRole("radio", { name: "my-mac, Mac, this computer" });
  await expect.element(here).toBeChecked();
  await expect
    .element(runsOn.getByRole("radio", { name: "my-mini, Linux, off" }))
    .not.toBeChecked();
  await expect.element(page.getByText("Now: my-mac.")).toBeVisible();

  await runsOn.getByRole("radio", { name: "my-air, Mac, awake" }).click();
  expect(native.setRoom).toHaveBeenCalledWith("work", "air", { kind: "usual" });
  await expect.element(page.getByText("Now: my-air.")).toBeVisible();
  await expect
    .element(
      page
        .getByRole("group", { name: "If my-air is off" })
        .getByRole("radio", { name: "Use my usual order" }),
    )
    .toBeChecked();
  await expect
    .element(
      page.getByText(
        "In Work, you choose for each request whether it runs on my-air or on this computer. A request with files cannot be sent. Run it here.",
      ),
    )
    .toBeVisible();
});

test("a new room asks once where its agent work runs", async () => {
  native.room.mockResolvedValue(room());
  await render(AgentWorkFields, { space: "work", fresh: true });
  await expect
    .element(page.getByRole("heading", { name: "Where does agent work for this room run?" }))
    .toBeVisible();
});

test("if it is off: try these in order, moved by buttons and reached by keyboard", async () => {
  native.room.mockResolvedValue(room({ runner: "mac" }));
  const ordered = room({
    runner: "mac",
    fallback: { kind: "order", order: ["air", "mini"] },
    now: { kind: "on", device: "mac", passed: [] },
  });
  native.setRoom.mockResolvedValueOnce(ordered);
  await render(AgentWorkFields, { space: "work" });
  const ifOff = page.getByRole("group", { name: "If my-mac is off" });
  await ifOff.getByRole("radio", { name: "Try these, in order…" }).click();
  expect(native.setRoom).toHaveBeenLastCalledWith("work", "mac", {
    kind: "order",
    order: ["air", "mini"],
  });
  const list = page.getByRole("list", { name: "Try these, in order…" });
  await expect.element(list.getByRole("checkbox", { name: "Try my-air" })).toBeChecked();
  await expect.element(list.getByRole("button", { name: "Move my-air up" })).toBeDisabled();
  await expect.element(list.getByRole("button", { name: "Move my-mini down" })).toBeDisabled();

  native.setRoom.mockResolvedValueOnce(
    room({ runner: "mac", fallback: { kind: "order", order: ["mini", "air"] } }),
  );
  await list.getByRole("button", { name: "Move my-air down" }).click();
  expect(native.setRoom).toHaveBeenLastCalledWith("work", "mac", {
    kind: "order",
    order: ["mini", "air"],
  });
  await expect.element(page.getByText("my-air is now number 2.")).toBeInTheDocument();
  // At the bottom now, the focus is on the button that still moves it.
  await expect.element(list.getByRole("button", { name: "Move my-air up" })).toHaveFocus();

  // Untick one: the order keeps only the ones ticked.
  native.setRoom.mockResolvedValueOnce(
    room({ runner: "mac", fallback: { kind: "order", order: ["air"] } }),
  );
  await list.getByRole("checkbox", { name: "Try my-mini" }).click();
  expect(native.setRoom).toHaveBeenLastCalledWith("work", "mac", { kind: "order", order: ["air"] });

  // Keyboard: from the checked computer, Tab reaches the fallback choice, then the list.
  (
    page.getByRole("radio", { name: "my-mac, Mac, this computer" }).element() as HTMLElement
  ).focus();
  await pressTab();
  await expect.element(page.getByRole("radio", { name: "Try these, in order…" })).toHaveFocus();
  await pressTab();
  await expect.element(list.getByRole("checkbox", { name: "Try my-air" })).toHaveFocus();
});

test("no computer can run it now: the line says why, and a refused change says so", async () => {
  native.room.mockResolvedValue(
    room({
      runner: "air",
      fallback: { kind: "none" },
      now: {
        kind: "nobody",
        tried: [{ device: "air", why: "not_allowed" }],
        waits: true,
      },
    }),
  );
  native.setRoom.mockResolvedValue(null);
  await render(AgentWorkFields, { space: "work" });
  await expect
    .element(page.getByText("No computer can run this now: my-air does not allow it."))
    .toBeVisible();
  await page.getByRole("radio", { name: "Use my usual order" }).click();
  await expect
    .element(page.getByRole("alert"))
    .toHaveTextContent("That change was not saved. Try again.");
  // What native holds shows again.
  await expect
    .element(page.getByRole("radio", { name: "Don't use another computer" }))
    .toBeChecked();
});

test("keys: this computer's keys or a named set, and the line says where its keys are", async () => {
  const sets = [
    {
      id: "s1",
      name: gave("Work keys"),
      standing: { kind: "on" as const, names: [gave("my-mini")] },
    },
  ];
  native.room.mockResolvedValue(room({ runner: "air", key_sets: sets }));
  native.setRoomKeys.mockResolvedValue(
    room({
      runner: "air",
      key_set: "s1",
      key_sets: sets,
      now: { kind: "on", device: "mac", passed: [{ device: "air", why: "no_keys" }] },
    }),
  );
  await render(AgentWorkFields, { space: "work" });
  const keys = page.getByRole("group", { name: "Keys" });
  await expect.element(keys.getByRole("radio", { name: "This computer's keys" })).toBeChecked();
  // Keyboard: from the fallback choice, Tab reaches the keys choice.
  (page.getByRole("radio", { name: "Use my usual order" }).element() as HTMLElement).focus();
  await pressTab();
  await expect.element(keys.getByRole("radio", { name: "This computer's keys" })).toHaveFocus();
  await keys.getByRole("radio", { name: "Work keys" }).click();
  expect(native.setRoomKeys).toHaveBeenCalledWith("work", "s1");
  await expect.element(keys.getByRole("radio", { name: "Work keys" })).toBeChecked();
  await expect
    .element(
      page.getByText(
        "Work keys: Keys are on my-mini only. Work that runs here uses this computer's keys. A room with its own key set cannot send work to another computer yet.",
      ),
    )
    .toBeVisible();
  await expect
    .element(page.getByText("my-air has no keys for Work keys. Next: my-mac."))
    .toBeVisible();
});

test("keys: with no key set made, the room says each computer uses its own", async () => {
  native.room.mockResolvedValue(room());
  await render(AgentWorkFields, { space: "work" });
  await expect
    .element(
      page.getByText("Keys: each computer's own. Make key sets in Settings › AI & connections."),
    )
    .toBeVisible();
  await expect.element(page.getByRole("group", { name: "Keys" })).not.toBeInTheDocument();
});

test("keys: a refused change shows what native holds again", async () => {
  const sets = [{ id: "s1", name: gave("Work keys"), standing: { kind: "nobody" as const } }];
  native.room.mockResolvedValue(room({ key_sets: sets }));
  native.setRoomKeys.mockResolvedValue(null);
  await render(AgentWorkFields, { space: "work" });
  const keys = page.getByRole("group", { name: "Keys" });
  await keys.getByRole("radio", { name: "Work keys" }).click();
  expect(native.setRoomKeys).toHaveBeenCalledWith("work", "s1");
  await expect
    .element(page.getByRole("alert"))
    .toHaveTextContent("That change was not saved. Try again.");
  await expect.element(keys.getByRole("radio", { name: "This computer's keys" })).toBeChecked();
  await expect.element(keys.getByRole("radio", { name: "Work keys" })).not.toBeChecked();
});

test("keys: a set refused because too many rooms have their own says so, politely", async () => {
  const sets = [{ id: "s1", name: gave("Work keys"), standing: { kind: "nobody" as const } }];
  native.room.mockResolvedValue(room({ key_sets: sets }));
  native.setRoomKeys.mockResolvedValue(room({ key_sets: sets, failed: true, rooms_full: 8 }));
  await render(AgentWorkFields, { space: "work" });
  const keys = page.getByRole("group", { name: "Keys" });
  await keys.getByRole("radio", { name: "Work keys" }).click();
  expect(native.setRoomKeys).toHaveBeenCalledWith("work", "s1");
  const said = page.getByText(
    "This computer already has 8 rooms with their own key set. Remove one first.",
  );
  await expect.element(said).toBeVisible();
  await expect.element(said).toHaveAttribute("aria-live", "polite");
  await expect.element(keys.getByRole("radio", { name: "This computer's keys" })).toBeChecked();
  // The reason is said once, not again as a bare failure.
  await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
});

test("another computer's suggestion shows, changes nothing, and Use it takes it", async () => {
  native.room.mockResolvedValue(
    room({ suggestion: { by: "air", runner: "mini", fallback: { kind: "none" } } }),
  );
  native.setRoom.mockResolvedValue(
    room({
      runner: "mini",
      fallback: { kind: "none" },
      now: { kind: "nobody", tried: [{ device: "mini", why: "off" }], waits: true },
    }),
  );
  await render(AgentWorkFields, { space: "work" });
  await expect
    .element(
      page.getByText(
        "my-air suggests running this room's agent work on my-mini. If my-mini is off, the work waits.",
      ),
    )
    .toBeVisible();
  // Shown only: this computer's own choice stands until the person takes it.
  expect(native.setRoom).not.toHaveBeenCalled();
  await expect
    .element(page.getByRole("radio", { name: "my-mac, Mac, this computer" }))
    .toBeChecked();
  const use = page.getByRole("button", { name: "Use my-air's suggestion" });
  await expect.element(use).toHaveTextContent("Use it");
  // Keyboard: from the checked computer, Tab reaches Use it.
  (
    page.getByRole("radio", { name: "my-mac, Mac, this computer" }).element() as HTMLElement
  ).focus();
  await pressTab();
  await expect.element(use).toHaveFocus();
  await userEvent.keyboard("{Enter}");
  expect(native.setRoom).toHaveBeenCalledWith("work", "mini", { kind: "none" });
  await expect.element(page.getByRole("radio", { name: "my-mini, Linux, off" })).toBeChecked();
  await expect.element(use).not.toBeInTheDocument();
  // The button is gone: the focus goes to the choice it made.
  await expect.element(page.getByRole("radio", { name: "my-mini, Linux, off" })).toHaveFocus();
});

test("another computer's key set shows, changes nothing, and Use it takes it", async () => {
  const sets = [{ id: "s1", name: gave("Work keys"), standing: { kind: "here" as const } }];
  native.room.mockResolvedValue(
    room({ key_sets: sets, keys_suggestion: { by: "air", set: "s1", name: gave("Work keys") } }),
  );
  native.setRoomKeys.mockResolvedValue(room({ key_sets: sets, key_set: "s1" }));
  await render(AgentWorkFields, { space: "work" });
  await expect
    .element(page.getByText("my-air suggests the key set Work keys for this room."))
    .toBeVisible();
  await expect.element(page.getByRole("radio", { name: "This computer's keys" })).toBeChecked();
  expect(native.setRoomKeys).not.toHaveBeenCalled();
  const use = page.getByRole("button", { name: "Use the key set Work keys" });
  (use.element() as HTMLElement).focus();
  await userEvent.keyboard("{Enter}");
  expect(native.setRoomKeys).toHaveBeenCalledWith("work", "s1");
  await expect.element(use).not.toBeInTheDocument();
  await expect.element(page.getByRole("radio", { name: "Work keys" })).toHaveFocus();
});

test("a computer nobody here chose is passed over in words", async () => {
  native.room.mockResolvedValue(
    room({
      runner: "air",
      now: { kind: "on", device: "mac", passed: [{ device: "air", why: "not_sent" }] },
    }),
  );
  await render(AgentWorkFields, { space: "work" });
  await expect
    .element(page.getByText("my-air was not chosen on this computer. Next: my-mac."))
    .toBeVisible();
});

test("a room choice refused because this computer keeps as many as it may says so", async () => {
  native.room.mockResolvedValue(room());
  native.setRoom.mockResolvedValue(room({ failed: true, full: true }));
  await render(AgentWorkFields, { space: "work" });
  await page.getByRole("radio", { name: "my-air, Mac, awake" }).click();
  const said = page.getByRole("status");
  await expect
    .element(said)
    .toHaveTextContent(
      "This computer keeps as many agent work choices as it may. The change was not saved.",
    );
  // The reason is said once, not again as a bare failure.
  await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
});

test.each([
  ["removed", "This room's key set was removed."],
  [
    "with_maker",
    "The computer that made this room's key set is no longer in your group, so the set ended.",
  ],
  ["lost", "This room's key set can no longer be used."],
] as const)("a room whose key set ended waits and says why: %s", async (keys_ended, why) => {
  const sets = [{ id: "s2", name: gave("Home keys"), standing: { kind: "here" as const } }];
  native.room.mockResolvedValue(
    room({ keys_ended, key_sets: sets, now: { kind: "keys_ended" as const } }),
  );
  native.setRoomKeys.mockResolvedValue(room({ key_sets: sets, key_set: "s2" }));
  await render(AgentWorkFields, { space: "work" });
  const line = page.getByText(
    `${why} The room's agent work waits. Choose another key set, or this computer's keys.`,
  );
  await expect.element(line).toBeVisible();
  await expect.element(line).toHaveAttribute("aria-live", "polite");
  await expect.element(page.getByText("Waiting: this room's key set ended.")).toBeVisible();
  // Neither way out is taken for the person.
  const keys = page.getByRole("group", { name: "Keys" });
  const own = keys.getByRole("radio", { name: "This computer's keys" });
  await expect.element(own).not.toBeChecked();
  await expect.element(keys.getByRole("radio", { name: "Home keys" })).not.toBeChecked();
  await expect.element(keys).toHaveAccessibleDescription(new RegExp(why.slice(0, 20), "u"));
  expect(native.setRoomKeys).not.toHaveBeenCalled();
  // Keyboard: Tab reaches the choice, though none is made.
  (page.getByRole("radio", { name: "Use my usual order" }).element() as HTMLElement).focus();
  await pressTab();
  await expect.element(own).toHaveFocus();
  await keys.getByRole("radio", { name: "Home keys" }).click();
  expect(native.setRoomKeys).toHaveBeenCalledWith("work", "s2");
  await expect.element(line).not.toBeInTheDocument();
  await expect.element(keys.getByRole("radio", { name: "Home keys" })).toBeChecked();
});

test("a computer that is alone can still give a room whose set ended its own keys", async () => {
  native.room.mockResolvedValue(
    room({ computers: [mac], keys_ended: "with_maker", now: { kind: "keys_ended" } }),
  );
  native.setRoomKeys.mockResolvedValue(room({ computers: [mac] }));
  await render(AgentWorkFields, { space: "work" });
  await expect
    .element(
      page.getByText(/The room's agent work waits until you choose this computer's keys\.$/u),
    )
    .toBeVisible();
  await expect.element(page.getByRole("group", { name: "Runs on" })).not.toBeInTheDocument();
  const own = page.getByRole("radio", { name: "This computer's keys" });
  (own.element() as HTMLElement).focus();
  await userEvent.keyboard(" ");
  expect(native.setRoomKeys).toHaveBeenCalledWith("work", null);
  // The choice stays in view, with the focus on it.
  await expect.element(own).toBeChecked();
  await expect.element(own).toHaveFocus();
  await expect.element(page.getByText("Now: my-mac.")).toBeVisible();
});
