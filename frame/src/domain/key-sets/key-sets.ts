import {
  commands,
  type KeySetProviderInput,
  type KeySetsStatus,
  type WorkModelProvider,
} from "$shared/ipc/bindings";

/*
 * Key sets: named groups of AI keys a room can use. Rust keeps each set's
 * name, server addresses and models as household records, and each key in
 * this computer's own vault (desktop/src/sync_key_sets.rs). A key goes in
 * here and never comes back out. Each call answers what native holds after
 * it; null when native did not answer.
 */

async function ask(call: () => Promise<KeySetsStatus>): Promise<KeySetsStatus | null> {
  try {
    return await call();
  } catch {
    return null;
  }
}

export const status = () => ask(() => commands.keySetsStatus());

export const add = (name: string) => ask(() => commands.keySetAdd(name));

export const rename = (set: string, name: string) => ask(() => commands.keySetRename(set, name));

export const remove = (set: string) => ask(() => commands.keySetRemove(set));

/** Keeps a set's providers, changed from `saw`, what the page shows: a set
 *  that is otherwise by now keeps them. */
export const setProviders = (
  set: string,
  saw: KeySetProviderInput[],
  providers: KeySetProviderInput[],
) => ask(() => commands.keySetProviders(set, saw, providers));

/** Keeps a key for `server`, the address the page shows, and no other. */
export const enterKey = (
  set: string,
  provider: WorkModelProvider,
  server: string | null,
  secret: string,
) => ask(() => commands.keySetEnterKey(set, provider, server, secret));

export const clearKey = (set: string, provider: WorkModelProvider) =>
  ask(() => commands.keySetClearKey(set, provider));

/** Allows this computer to use `server` with `models`, as the page shows them,
 *  without a key. */
export const useServer = (set: string, server: string, models: string[]) =>
  ask(() => commands.keySetUseServer(set, server, models));

/** Deletes from this computer the keys of a set another computer removed. */
export const deleteKeys = (set: string) => ask(() => commands.keySetDeleteKeys(set));
