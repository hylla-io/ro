import { render } from "vitest-browser-svelte";
import { vi } from "vitest";
import { agentRuns } from "$domain/agent-runs";
import { workSession } from "$domain/work";
import { WorkEnvironmentSession } from "$domain/work-environment";
import type { RunTarget, WorkEnvironmentSnapshot } from "$shared/ipc/bindings";
import { gave } from "$shared/lib/tests/names";
import WorkEnvironmentWorkspace from "../components/WorkEnvironmentWorkspace.svelte";

/** my-mac, awake, the first computer, which the room Work sends its work to. */
export const target = (more: Partial<RunTarget> = {}): RunTarget => ({
  first: {
    id: "mac",
    name: gave("my-mac"),
    kind: "mac",
    state: "awake",
    allowed: false,
    first: true,
  },
  chosen: true,
  blocked: null,
  doubt: null,
  ...more,
});

/** The Work surface of the room Work, on a computer that is not the first. */
export async function stage(profile: string, more: Partial<WorkEnvironmentSnapshot> = {}) {
  agentRuns.runs = [];
  agentRuns.picks.clear();
  agentRuns.unsent.clear();
  agentRuns.outcomes.clear();
  agentRuns.busy.clear();
  agentRuns.asking.clear();
  const snapshot: WorkEnvironmentSnapshot = {
    version: 1,
    id: "00000000000000000000000003",
    profile,
    space: "work",
    title: "Trip",
    lifecycle: "active",
    revision: "1",
    elements: [],
    areas: [],
    view: { revision: "1", x: 0, y: 0, zoom_milli: 1000, placements: [] },
    ...more,
  };
  const session = new WorkEnvironmentSession(profile, "work");
  session.snapshot = snapshot;
  session.selected = snapshot.id;
  const objective = workSession(profile)!;
  vi.spyOn(objective, "start").mockResolvedValue();
  const create = vi.spyOn(objective, "create").mockResolvedValue(false);
  vi.spyOn(session, "edit").mockResolvedValue(true);
  const screen = await render(WorkEnvironmentWorkspace, {
    session,
    tabs: [],
    spaceName: "Work",
    aiEnabled: true,
    onopen: vi.fn(),
    onnewtab: vi.fn(),
  });
  const root = screen.container.querySelector<HTMLElement>(".environment")!;
  root.style.height = "720px";
  root.style.width = "1100px";
  const field = screen.getByRole("textbox", { name: "What do you want to do?", exact: true });
  return {
    screen,
    root,
    session,
    objective,
    /** Each request that was started on this computer. */
    create,
    field,
    notice: () => root.querySelector<HTMLElement>(".send-notice [role=status]"),
    async close() {
      await screen.unmount();
      session.dispose();
      objective.dispose();
    },
  };
}
