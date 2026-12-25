import { gave } from "$shared/lib/tests/names";
import { afterEach, expect, test, vi } from "vitest";
import { userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import type { Settlement } from "$domain/operations";
import { spaceFixture } from "$shared/testing/fixtures";
import SpaceEditor from "../components/SpaceEditor.svelte";

const native = vi.hoisted(() => ({
  update: vi.fn<typeof import("$domain/tabs").tabs.updateSpace>(),
  remove: vi.fn<typeof import("$domain/tabs").tabs.deleteSpace>(),
  profile: "personal",
  kind: "default" as "default" | "incognito",
  login: null as string | null,
  sets: [] as { id: string; name: string; spaces: string[] }[],
  available: true,
  ask: null as object | null,
  protection: false,
}));
vi.mock("$domain/tabs", () => ({
  tabs: {
    updateSpace: native.update,
    deleteSpace: native.remove,
    profile: () => ({ id: native.profile, kind: native.kind }),
    spaces: () => [
      {
        id: "studio",
        login: native.login,
        tabs: 1,
        protection: (
          ["round_page_size", "strict", "tracking_codes", "cookie_banners"] as const
        ).map((option) => ({
          option,
          choice: "inherit",
          app_default: false,
          on: false,
          forced_by_strict: false,
        })),
      },
    ],
    loginSets: () => native.sets,
    loginSetsAvailable: () => native.available,
    protectionAvailable: () => native.protection,
    setSpaceProtection: vi.fn(),
    reloadSpacePages: vi.fn(),
    storeAsk: () => native.ask,
  },
}));

// One computer, as on most Macs: the editor shows nothing about agent work.
const agent = vi.hoisted(() => ({
  room: vi.fn(async (_space: string) => ({
    computers: [
      {
        id: "mac",
        name: gave("my-mac"),
        kind: "mac",
        state: "this_computer" as const,
        allowed: false,
      },
    ],
    runner: null,
    fallback: { kind: "usual" as const },
    now: { kind: "here" as const },
    failed: false,
    key_set: null,
    keys_ended: null,
    keys_suggestion: null,
    key_sets: [],
  })),
}));
vi.mock("$domain/agent-work", async (original) => ({
  ...(await original<typeof import("$domain/agent-work")>()),
  agentWork: { room: agent.room, setRoom: vi.fn() },
}));

const applied: Settlement = { outcome: "applied", disposition: null };
const denied: Settlement = { outcome: "rejected", disposition: null };

function later() {
  let reply!: (result: Settlement) => void;
  const promise = new Promise<Settlement>((resolve) => (reply = resolve));
  return { promise, reply };
}

async function edit() {
  native.update.mockResolvedValue(applied);
  const close = vi.fn();
  const screen = await render(SpaceEditor, {
    space: spaceFixture("studio", "Studio"),
    deletable: true,
    onclose: close,
  });
  const name = screen.getByRole("textbox", { name: "Name" });
  const done = screen.getByRole("button", { name: "Done" });
  return { screen, close, name, done };
}

afterEach(() => {
  native.update.mockReset();
  native.remove.mockReset();
  native.profile = "personal";
  native.kind = "default";
  native.login = null;
  native.sets = [];
  native.available = true;
  native.ask = null;
  native.protection = false;
});

test("Done waits for the name and keeps it available to retry after a refusal", async () => {
  const first = later();
  native.update.mockReturnValueOnce(first.promise).mockResolvedValueOnce(applied);
  const { screen, close, name, done } = await edit();
  await name.fill("Atelier");
  await done.click();
  expect(native.update).toHaveBeenCalledOnce();
  expect(close).not.toHaveBeenCalled();

  first.reply(denied);
  await expect.element(screen.getByRole("alert")).toBeVisible();
  await expect.element(name).toHaveValue("Atelier");
  expect(close).not.toHaveBeenCalled();
  await done.click();
  await expect.poll(() => close.mock.calls).toEqual([[true]]);
  expect(native.update).toHaveBeenCalledTimes(2);
  expect(native.update).toHaveBeenLastCalledWith("studio", "Atelier", expect.anything());
});

test.each([
  denied,
  { outcome: "failed", reason: "timeout" },
  { outcome: "deferred", disposition: null },
] satisfies Settlement[])("one click on Done sends one update on $outcome", async (result) => {
  native.update.mockResolvedValueOnce(result);
  const { screen, close, name, done } = await edit();
  await name.fill("Atelier");
  await done.click();
  await expect.element(screen.getByRole("alert")).toBeVisible();
  expect(native.update).toHaveBeenCalledOnce();
  expect(close).not.toHaveBeenCalled();
});

test("Enter waits for the last edit queued behind an earlier save", async () => {
  const first = later();
  const last = later();
  native.update.mockReturnValueOnce(first.promise).mockReturnValueOnce(last.promise);
  const { screen, close, name } = await edit();
  await screen.getByRole("radio", { name: "Color 7" }).click();
  await name.fill("Atelier");
  await userEvent.keyboard("{Enter}");
  expect(close).not.toHaveBeenCalled();
  expect(native.update).toHaveBeenCalledOnce();
  first.reply(denied);
  await expect.poll(() => native.update.mock.calls.length).toBe(2);
  expect(native.update).toHaveBeenLastCalledWith("studio", "Atelier", {
    icon: null,
    color: 6,
    theme: null,
  });
  expect(close).not.toHaveBeenCalled();
  last.reply({ outcome: "no_op", disposition: null });
  await expect.poll(() => close.mock.calls).toEqual([[true]]);
});

test("a broken reply releases Done for another attempt", async () => {
  native.update.mockRejectedValueOnce(new Error("disconnected")).mockResolvedValueOnce(applied);
  const { screen, close, name, done } = await edit();
  await name.fill("Studio 2");
  await userEvent.keyboard("{Enter}");
  await expect.element(screen.getByRole("alert")).toBeVisible();
  expect(close).not.toHaveBeenCalled();
  await done.click();
  await expect.poll(() => close.mock.calls).toEqual([[true]]);
});

test("Escape while saving restores the original once and cancels Done", async () => {
  const first = later();
  native.update.mockReturnValueOnce(first.promise);
  const { close, name, done } = await edit();
  await name.fill("Atelier");
  await done.click();
  await userEvent.keyboard("{Escape}");
  first.reply(applied);
  await expect.poll(() => native.update.mock.calls.length).toBe(2);
  expect(native.update).toHaveBeenLastCalledWith("studio", "Studio", expect.anything());
  expect(close.mock.calls).toEqual([[false]]);
});

test("a reply after unmount cannot close the next editor", async () => {
  const first = later();
  native.update.mockReturnValueOnce(first.promise);
  const { screen, close, name, done } = await edit();
  await name.fill("Atelier");
  await done.click();
  await screen.unmount();
  first.reply(applied);
  await first.promise;
  expect(close).not.toHaveBeenCalled();
});

test("a profile switch drops a queued name when the editor leaves", async () => {
  const { screen, close, name } = await edit();
  await name.fill("Atelier");
  native.profile = "different";
  await screen.unmount();
  expect(native.update).not.toHaveBeenCalled();
  expect(close).not.toHaveBeenCalled();
});

test("a later edit cancels the pending close", async () => {
  const first = later();
  native.update.mockReturnValueOnce(first.promise).mockResolvedValueOnce(applied);
  const { close, name, done } = await edit();
  await name.fill("Atelier");
  await done.click();
  await name.fill("Personal");
  first.reply(applied);
  await first.promise;
  expect(close).not.toHaveBeenCalled();
  await done.click();
  await expect.poll(() => close.mock.calls).toEqual([[true]]);
  expect(native.update).toHaveBeenLastCalledWith("studio", "Personal", expect.anything());
});

test("a failed deletion keeps confirmation open and releases its button", async () => {
  const first = later();
  native.remove.mockReturnValueOnce(first.promise).mockResolvedValueOnce(applied);
  const { screen, close } = await edit();
  await screen.getByRole("button", { name: "Delete…" }).click();
  const confirm = screen.getByRole("button", { name: "Delete Room" });
  await confirm.click();
  await userEvent.keyboard("{Escape}");
  await expect.element(confirm).toBeDisabled();
  first.reply(denied);
  await expect.element(screen.getByRole("alert")).toBeVisible();
  expect(close).not.toHaveBeenCalled();
  await confirm.click();
  await expect.poll(() => close.mock.calls).toEqual([[true]]);
  expect(native.remove).toHaveBeenCalledTimes(2);
});

test("confirmation waits for the queued name before deleting", async () => {
  const nameReply = later();
  native.update.mockReturnValueOnce(nameReply.promise);
  native.remove.mockResolvedValueOnce(applied);
  const { screen, close, name } = await edit();
  await name.fill("New name");
  await screen.getByRole("button", { name: "Delete…" }).click();
  const confirm = screen.getByRole("button", { name: "Delete Room" });
  await expect.element(confirm).toBeDisabled();
  expect(native.remove).not.toHaveBeenCalled();
  nameReply.reply(applied);
  await expect.element(confirm).toBeEnabled();
  await confirm.click();
  await expect.poll(() => close.mock.calls).toEqual([[true]]);
  expect(native.remove).toHaveBeenCalledExactlyOnceWith("studio");
});

test("canceling a refused removal does not repeat the last save", async () => {
  native.remove.mockRejectedValueOnce(new Error("disconnected"));
  const { screen, close, done } = await edit();
  await screen.getByRole("button", { name: "Delete…" }).click();
  await screen.getByRole("button", { name: "Delete Room" }).click();
  await expect.element(screen.getByRole("alert")).toBeVisible();
  await screen.getByRole("button", { name: "Cancel" }).click();
  await done.click();
  expect(close.mock.calls).toEqual([[true]]);
  expect(native.update).not.toHaveBeenCalled();
});

const HELP = "Sites in this room keep their own sign-ins. Extensions do not run in these tabs yet.";

test("one labelled picker offers Main, each set and New sign-ins…", async () => {
  native.sets = [
    { id: "work", name: "Work", spaces: [] },
    { id: "client", name: "Client", spaces: [] },
  ];
  const { screen } = await edit();
  const picker = screen.getByRole("combobox", { name: "Sign-ins" });
  await expect.element(picker).toHaveValue("");
  const options = [...picker.element().querySelectorAll("option")].map((option) => option.text);
  expect(options).toEqual(["Main", "Work", "Client", "New sign-ins…"]);
  // Main keeps the profile's own sign-ins: nothing to explain.
  expect(screen.getByText(HELP).query()).toBeNull();
});

test("a platform without set stores offers no sign-ins picker", async () => {
  native.available = false;
  native.sets = [{ id: "work", name: "Work", spaces: [] }];
  const { screen } = await edit();
  await expect.element(screen.getByRole("textbox", { name: "Name" })).toBeVisible();
  expect(screen.getByRole("combobox", { name: "Sign-ins" }).query()).toBeNull();
});

test("Escape under an open sign-ins question leaves the editor to it", async () => {
  native.ask = { ask: 1 };
  const { screen, close, name } = await edit();
  await name.fill("Renamed");
  await userEvent.keyboard("{Escape}");
  // The question takes Escape; the editor neither restores nor closes.
  await expect.element(name).toHaveValue("Renamed");
  expect(close).not.toHaveBeenCalled();
  native.ask = null;
  await userEvent.keyboard("{Escape}");
  await expect.element(screen.getByRole("textbox", { name: "Name" })).toHaveValue("Studio");
});

test("choosing a set sends it alone and the picker follows what native holds", async () => {
  native.sets = [{ id: "work", name: "Work", spaces: [] }];
  const { screen } = await edit();
  const picker = screen.getByRole("combobox", { name: "Sign-ins" });
  await picker.selectOptions("Work");
  await expect
    .poll(() => native.update.mock.lastCall)
    .toEqual([
      "studio",
      "Studio",
      { icon: null, color: 0, theme: null },
      { kind: "set", id: "work" },
    ]);
  // Native asked first and has not changed it: the picker shows Main again.
  await expect.element(picker).toHaveValue("");
  // A later change keeps whatever native holds.
  await screen.getByRole("radio", { name: "Color 7" }).click();
  await expect.poll(() => native.update.mock.calls.length).toBe(2);
  expect(native.update.mock.lastCall).toHaveLength(3);
});

test("a space with its own sign-ins says what that means, extensions included", async () => {
  native.login = "work";
  native.sets = [{ id: "work", name: "Work", spaces: ["Studio"] }];
  const { screen } = await edit();
  const picker = screen.getByRole("combobox", { name: "Sign-ins" });
  await expect.element(picker).toHaveValue("work");
  await expect.element(picker).toHaveAccessibleDescription(HELP);
});

test("New sign-ins… asks for a name, by keyboard too, and Escape steps back", async () => {
  const { screen, close } = await edit();
  const picker = screen.getByRole("combobox", { name: "Sign-ins" });
  await picker.selectOptions("New sign-ins…");
  const name = screen.getByRole("textbox", { name: "Name for the new sign-ins" });
  await expect.element(name).toHaveFocus();
  await userEvent.keyboard("{Escape}");
  await expect.element(name).not.toBeInTheDocument();
  await expect.element(picker).toHaveFocus();
  await expect.element(picker).toHaveValue("");
  expect(close).not.toHaveBeenCalled();

  await picker.selectOptions("New sign-ins…");
  await screen.getByRole("textbox", { name: "Name for the new sign-ins" }).fill("  Client  ");
  await userEvent.keyboard("{Enter}");
  await expect
    .poll(() => native.update.mock.lastCall?.[3])
    .toEqual({ kind: "new", name: "Client" });
  expect(close).not.toHaveBeenCalled();
});

test("a private window shows no sign-ins picker", async () => {
  native.kind = "incognito";
  const { screen } = await edit();
  expect(screen.getByRole("combobox", { name: "Sign-ins" }).query()).toBeNull();
});

test("the room's privacy choices follow sign-ins, only where the platform keeps them", async () => {
  native.protection = true;
  const { screen } = await edit();
  const signIns = screen.getByRole("combobox", { name: "Sign-ins" });
  const strict = screen.getByRole("combobox", { name: "Strict" });
  await expect.element(screen.getByRole("group", { name: "Privacy" })).toBeVisible();
  await expect.element(strict).toHaveValue("inherit");
  // Under Sign-ins in reading order.
  expect(
    signIns.element().compareDocumentPosition(strict.element()) & Node.DOCUMENT_POSITION_FOLLOWING,
  ).toBeTruthy();
  await screen.unmount();

  native.protection = false;
  const again = await edit();
  await expect.element(again.screen.getByRole("textbox", { name: "Name" })).toBeVisible();
  expect(again.screen.getByRole("group", { name: "Privacy" }).query()).toBeNull();
});

test("with one computer a new room asks nothing about agent work and shows no group for it", async () => {
  native.update.mockResolvedValue(applied);
  const screen = await render(SpaceEditor, {
    space: spaceFixture("studio", "Studio"),
    fresh: true,
    deletable: true,
    onclose: vi.fn(),
  });
  await expect.poll(() => agent.room.mock.calls).toEqual([["studio"]]);
  await expect.element(screen.getByRole("textbox", { name: "Name" })).toBeVisible();
  expect(screen.container.textContent).not.toContain("Agent work");
  expect(screen.container.textContent).not.toContain("Where does agent work");
  expect(screen.container.querySelectorAll('input[type="radio"]')).toHaveLength(0);
});
