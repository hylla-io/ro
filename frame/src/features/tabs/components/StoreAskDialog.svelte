<script lang="ts">
  import * as m from "$shared/i18n/messages";
  import type { StoreAskView } from "$shared/ipc/bindings";
  import { tabs } from "$domain/tabs";
  import { holdChromeModal } from "$domain/surface";
  import Button from "$shared/ui/Button";

  // Native asks before a page reloads in other sign-ins: the move is what the
  // person asked for, but the sites there may not know them. Focus starts on
  // Cancel, Escape cancels, and focus goes back to the tab.
  let ask = $derived(tabs.storeAsk());
  let dialog = $state<HTMLDialogElement>();
  let cancel = $state<HTMLButtonElement>();
  let shown = $state.raw<StoreAskView | null>(null);
  let answering = $state(false);
  let opener: HTMLElement | null = null;
  const uid = $props.id();

  $effect(() => {
    if (ask) return holdChromeModal();
  });

  $effect(() => {
    const next = ask;
    if (!dialog) return;
    if (next && !dialog.open) {
      opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      shown = next;
      dialog.showModal();
      cancel?.focus();
    } else if (next && next.ask !== shown?.ask) {
      // A newer question: native dropped the one showing, as if cancelled.
      // The dialog closes and opens anew, so its words are read out and
      // focus starts on Cancel again; a yes never lands on unread text.
      // The close event comes later, with the dialog open, so focus stays.
      dialog.close();
      shown = next;
      dialog.showModal();
      cancel?.focus();
    } else if (next) {
      shown = next;
    } else if (dialog.open) {
      dialog.close();
    }
  });

  async function answer(accept: boolean) {
    const question = shown;
    if (!question || answering) return;
    answering = true;
    try {
      await tabs.answerStoreAsk(question.ask, accept);
    } finally {
      answering = false;
    }
    // Native drops the question either way; close now so focus can return
    // even if its projection is still on the way. A newer question stays.
    const now = tabs.storeAsk();
    if (dialog?.open && (now === null || now.ask === question.ask)) dialog.close();
  }

  function closed() {
    if (!dialog?.isConnected || dialog.open) return;
    const tab = shown?.tab;
    shown = null;
    const row = tab
      ? document.querySelector<HTMLElement>(`[data-zephium-tab-id="${CSS.escape(tab)}"]`)
      : null;
    const target = row?.isConnected ? row : opener?.isConnected ? opener : null;
    opener = null;
    target?.focus();
  }

  const title = $derived(
    shown === null
      ? ""
      : shown.kind === "move"
        ? m.store_ask_move_title({ space: shown.space_name })
        : m.store_ask_change_title({ space: shown.space_name }),
  );
  const body = $derived(
    shown?.kind === "change"
      ? m.store_ask_change_body()
      : (shown?.pages ?? 1) > 1
        ? m.store_ask_move_many_body({ count: shown?.pages ?? 1 })
        : m.store_ask_move_body(),
  );
</script>

<dialog
  bind:this={dialog}
  class="store-ask"
  role="alertdialog"
  aria-modal="true"
  aria-labelledby={`${uid}-title`}
  aria-describedby={`${uid}-body`}
  onclose={closed}
  oncancel={(event) => {
    event.preventDefault();
    void answer(false);
  }}
>
  <h2 id={`${uid}-title`}>{title}</h2>
  <p id={`${uid}-body`}>{body}</p>
  <footer>
    <Button bind:ref={cancel} disabled={answering} onclick={() => void answer(false)}>
      {m.store_ask_cancel()}
    </Button>
    <Button variant="primary" pending={answering} onclick={() => void answer(true)}>
      {shown?.kind === "change" ? m.store_ask_change() : m.store_ask_move()}
    </Button>
  </footer>
</dialog>

<style>
  .store-ask {
    box-sizing: border-box;
    inline-size: min(420px, calc(100vw - 48px));
    max-block-size: calc(100vh - 48px);
    margin: auto;
    padding: 24px;
    overflow-y: auto;
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-card);
    color: var(--color-text);
    background: var(--color-raised);
    box-shadow: var(--shadow-overlay);
  }

  .store-ask[open] {
    animation: interface-fade var(--motion-base) var(--ease-out);
  }

  h2 {
    margin: 0;
    font-size: 17px;
    font-weight: 600;
    line-height: 1.35;
    letter-spacing: -0.01em;
  }

  p {
    margin: 8px 0 0;
    color: var(--color-muted);
    font-size: var(--text-label);
    line-height: 1.55;
  }

  footer {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-block-start: 22px;
  }

  @media (prefers-reduced-motion: reduce) {
    .store-ask[open] {
      animation: none;
    }
  }
</style>
