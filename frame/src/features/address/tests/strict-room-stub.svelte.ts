import type { SpaceView } from "$shared/ipc/bindings";

/** What the tabs domain says about the room in front, as reactive as the real one. */
export const room = $state<{ available: boolean; space: SpaceView | undefined }>({
  available: true,
  space: undefined,
});
