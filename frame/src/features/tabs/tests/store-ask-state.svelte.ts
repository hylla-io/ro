import type { StoreAskView } from "$shared/ipc/bindings";

// The one question the mocked tabs domain holds, reactive like the real one.
let ask = $state.raw<StoreAskView | null>(null);

export function setAsk(next: StoreAskView | null) {
  ask = next;
}

export function tabsMock(native: { answer: (ask: string, accept: boolean) => unknown }) {
  return {
    storeAsk: () => ask,
    answerStoreAsk: (id: string, accept: boolean) => native.answer(id, accept),
  };
}
