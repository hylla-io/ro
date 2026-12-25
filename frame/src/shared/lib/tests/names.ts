import type { ShownName } from "$shared/ipc/bindings";

/** A name this computer gave, for a test's stage. */
export const gave = (raw: string): ShownName => ({ raw, vouched: true });

/** A name another device gave: said as its claim. */
export const claims = (raw: string): ShownName => ({ raw, vouched: false });
