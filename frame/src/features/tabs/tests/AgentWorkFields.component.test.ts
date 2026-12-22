import { afterEach, expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page } from "vitest/browser";
import type { AgentComputer, AgentFallback, RoomAgentWork } from "$shared/ipc/bindings";
import { pressTab } from "$shared/testing/keyboard";
import AgentWorkFields from "../components/AgentWorkFields.svelte";

const native = vi.hoisted(() => ({
  room: vi.fn<(space: string) => Promise<RoomAgentWork | null>>(),
  setRoom:
    vi.fn<
      (space: string, runner: string, fallback: AgentFallback) => Promise<RoomAgentWork | null>
    >(),
}));
vi.mock("$domain/agent-work", async (original) => ({
  ...(await original<typeof import("$domain/agent-work")>()),
  agentWork: { room: native.room, setRoom: native.setRoom },
}));

const mac: AgentComputer = {
  id: "mac",
  name: "my-mac",
  kind: "mac",
  state: "this_computer",
  allowed: false,
};
const air: AgentComputer = {
  id: "air",
  name: "my-air",
  kind: "mac",
  state: "awake",
  allowed: true,
};
const mini: AgentComputer = {
  id: "mini",
  name: "my-mini",
  kind: "linux",
  state: "off",
  allowed: false,
};

function room(overrides: Partial<RoomAgentWork> = {}): RoomAgentWork {
  return {
    computers: [mac, air, mini],
    runner: null,
    fallback: { kind: "usual" },
    now: { kind: "here" },
    failed: false,
    ...overrides,
  };
}

afterEach(() => {
  native.room.mockReset();
  native.setRoom.mockReset();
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
        "For now, agent work runs on the computer you start it on. Running it on my-air comes in a later version.",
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
