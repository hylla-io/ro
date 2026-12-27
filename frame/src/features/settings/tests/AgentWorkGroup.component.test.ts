import { claims, gave } from "$shared/lib/tests/names";
import { afterEach, expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page } from "vitest/browser";
import type { AgentComputer, AgentWorkStatus } from "$shared/ipc/bindings";
import { pressTab } from "$shared/testing/keyboard";
import AgentWorkGroup from "../components/sync/AgentWorkGroup.svelte";

const native = vi.hoisted(() => ({
  status: vi.fn<() => Promise<AgentWorkStatus | null>>(),
  setUsual: vi.fn<(order: string[]) => Promise<AgentWorkStatus | null>>(),
  setAllowed: vi.fn<(device: string, allowed: boolean) => Promise<AgentWorkStatus | null>>(),
}));
vi.mock("$domain/agent-work", async (original) => ({
  ...(await original<typeof import("$domain/agent-work")>()),
  agentWork: {
    status: native.status,
    setUsual: native.setUsual,
    setAllowed: native.setAllowed,
  },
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
  allowed: false,
  first: true,
};
const mini: AgentComputer = {
  id: "mini",
  name: gave("my-mini"),
  kind: "linux",
  state: "not_heard",
  allowed: true,
  first: false,
};

const status = (computers: AgentComputer[], failed = false, full = false): AgentWorkStatus => ({
  computers,
  failed,
  full,
});

afterEach(() => {
  native.status.mockReset();
  native.setUsual.mockReset();
  native.setAllowed.mockReset();
});

test("with one computer Settings shows nothing about agent work", async () => {
  native.status.mockResolvedValue(status([mac]));
  const screen = await render(AgentWorkGroup);
  await expect.poll(() => native.status.mock.calls.length).toBe(1);
  expect(screen.container.textContent?.trim()).toBe("");
});

test("the usual order: each computer in words, moved by buttons, the focus kept", async () => {
  native.status.mockResolvedValue(status([mac, air, mini]));
  await render(AgentWorkGroup);
  const list = page.getByRole("list", { name: "Your usual order for agent work" });
  await expect.element(list).toBeVisible();
  await expect.element(list.getByText("Mac · this computer")).toBeVisible();
  await expect.element(list.getByText("Linux · not heard from yet")).toBeVisible();
  await expect.element(list.getByRole("button", { name: "Move my-mac up" })).toBeDisabled();
  await expect.element(list.getByRole("button", { name: "Move my-mini down" })).toBeDisabled();

  native.setUsual.mockResolvedValueOnce(status([air, mac, mini]));
  await list.getByRole("button", { name: "Move my-air up" }).click();
  expect(native.setUsual).toHaveBeenCalledWith(["air", "mac", "mini"]);
  await expect.element(page.getByText("my-air is now number 1.")).toBeInTheDocument();
  await expect.element(list.getByRole("button", { name: "Move my-air down" })).toHaveFocus();
  const rows = list.getByRole("listitem").elements();
  expect(rows.map((row) => row.querySelector("h3")?.textContent)).toEqual([
    "my-air",
    "my-mac",
    "my-mini",
  ]);
});

test("each other computer can be let to start agent work here; this one has no switch", async () => {
  native.status.mockResolvedValue(status([mac, air, mini]));
  native.setAllowed.mockResolvedValue(status([mac, { ...air, allowed: true }, mini]));
  await render(AgentWorkGroup);
  await expect
    .element(page.getByRole("switch", { name: "my-mini can start agent work on this computer" }))
    .toBeChecked();
  await expect
    .element(page.getByRole("switch", { name: "my-mac can start agent work on this computer" }))
    .not.toBeInTheDocument();
  const airSwitch = page.getByRole("switch", {
    name: "my-air can start agent work on this computer",
  });
  await expect.element(airSwitch).not.toBeChecked();
  await airSwitch.click();
  expect(native.setAllowed).toHaveBeenCalledWith("air", true);
  await expect.element(airSwitch).toBeChecked();
  await expect
    .element(
      page.getByText(
        "A computer you allow uses this computer's AI keys, which may cost money. You can turn it off at any time.",
      ),
    )
    .toBeVisible();

  // Keyboard: the moves and the switches are reached in reading order.
  (page.getByRole("button", { name: "Move my-mac down" }).element() as HTMLElement).focus();
  await pressTab();
  await expect.element(airSwitch).toHaveFocus();
  await pressTab();
  await expect.element(page.getByRole("button", { name: "Move my-air up" })).toHaveFocus();
});

test("a change not kept says so", async () => {
  native.status.mockResolvedValue(status([mac, air]));
  native.setAllowed.mockResolvedValue(status([mac, air], true));
  await render(AgentWorkGroup);
  await page.getByRole("switch", { name: "my-air can start agent work on this computer" }).click();
  await expect
    .element(page.getByRole("alert"))
    .toHaveTextContent("That change was not saved. Try again.");
});

test("where agent work may go is said once, in words, with no switch for it", async () => {
  native.status.mockResolvedValue(status([mac, air, mini]));
  await render(AgentWorkGroup);
  const help =
    "Work goes to another computer only when you chose that computer here, for the room or in your usual order, and that computer lets it start.";
  await expect.element(page.getByText(help)).toBeVisible();
  expect(page.getByText(help).elements()).toHaveLength(1);
  // One switch for each other computer: whether it may start work here.
  expect(page.getByRole("switch").elements()).toHaveLength(2);
});

test("a choice refused because this computer keeps as many as it may says so politely", async () => {
  native.status.mockResolvedValue(status([mac, air]));
  native.setAllowed.mockResolvedValue(status([mac, air], false, true));
  await render(AgentWorkGroup);
  await page.getByRole("switch", { name: "my-air can start agent work on this computer" }).click();
  const said = page.getByRole("status");
  await expect
    .element(said)
    .toHaveTextContent(
      "This computer keeps as many agent work choices as it may. The change was not saved.",
    );
  await expect.element(page.getByRole("alert")).not.toBeInTheDocument();
});

test("a computer this one did not name is listed by its own claim", async () => {
  native.status.mockResolvedValue(status([mac, { ...air, name: claims("Desk") }]));
  await render(AgentWorkGroup);
  await expect.element(page.getByRole("heading", { name: "calls itself “Desk”" })).toBeVisible();
  await expect.element(page.getByRole("heading", { name: "my-mac", exact: true })).toBeVisible();
});
