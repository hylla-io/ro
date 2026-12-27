import "$styles/global.css";
import { expect, test, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import { page } from "vitest/browser";
import type { AgentComputer, RoomAgentWork } from "$shared/ipc/bindings";
import { gave } from "$shared/lib/tests/names";
import AgentWorkFields from "../components/AgentWorkFields.svelte";

const native = vi.hoisted(() => ({ room: vi.fn<() => Promise<RoomAgentWork | null>>() }));
vi.mock("$domain/agent-work", async (original) => ({
  ...(await original<typeof import("$domain/agent-work")>()),
  agentWork: { room: native.room },
}));

const computer = (id: string, state: AgentComputer["state"], first = false): AgentComputer => ({
  id,
  name: gave(`my-${id}`),
  kind: "mac",
  state,
  allowed: false,
  first,
});
const looks: [string, AgentComputer[], string, string][] = [
  [
    "room-later-first",
    [computer("air", "this_computer"), computer("mac", "awake", true)],
    "mac",
    "In Work, you choose for each request",
  ],
  [
    "room-later-not-first",
    [computer("air", "this_computer"), computer("mac", "awake", true), computer("mini", "awake")],
    "mini",
    "Work cannot be sent to my-mini yet",
  ],
  [
    "room-later-from-first",
    [computer("mac", "this_computer", true), computer("air", "awake")],
    "air",
    "This is your first computer.",
  ],
];

test("what a room's choice of a computer does today, in each case", async () => {
  await page.viewport(520, 720);
  for (const [name, computers, runner, line] of looks) {
    native.room.mockResolvedValue({
      computers,
      runner,
      fallback: { kind: "usual" },
      now: { kind: "on", device: runner, passed: [] },
      suggestion: null,
      failed: false,
      full: false,
      key_set: null,
      keys_ended: null,
      keys_suggestion: null,
      key_sets: [],
      rooms_full: null,
    });
    const screen = await render(AgentWorkFields, { space: "work" });
    screen.container.style.cssText = "padding: 24px; background: var(--color-surface)";
    await expect.element(page.getByText(line)).toBeVisible();
    for (const theme of ["light", "dark"]) {
      document.documentElement.dataset.theme = theme;
      await new Promise((done) => setTimeout(done, 250));
      await page
        .elementLocator(screen.container)
        .screenshot({ path: `../../../../../target/look/runs/${name}-${theme}.png` });
    }
    await screen.unmount();
  }
});
