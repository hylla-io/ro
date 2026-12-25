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

export const setProviders = (set: string, providers: KeySetProviderInput[]) =>
  ask(() => commands.keySetProviders(set, providers));

export const enterKey = (set: string, provider: WorkModelProvider, secret: string) =>
  ask(() => commands.keySetEnterKey(set, provider, secret));

export const clearKey = (set: string, provider: WorkModelProvider) =>
  ask(() => commands.keySetClearKey(set, provider));

/** Allows this computer to use `server`, the one the set names, without a key. */
export const useServer = (set: string, server: string) =>
  ask(() => commands.keySetUseServer(set, server));

/** Deletes from this computer the keys of a set another computer removed. */
export const deleteKeys = (set: string) => ask(() => commands.keySetDeleteKeys(set));
