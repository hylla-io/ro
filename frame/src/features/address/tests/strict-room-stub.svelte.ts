import type { SpaceView, TabView } from "$shared/ipc/bindings";

/** What the tabs domain says about the rooms and the pages, as reactive as the real one. */
export const room = $state<{ available: boolean; spaces: SpaceView[]; tabs: TabView[] }>({
  available: true,
  spaces: [],
  tabs: [],
});
