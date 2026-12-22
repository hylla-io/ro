<script lang="ts">
  import type { MobileController } from "../controller.svelte";
  import { copy } from "../copy";
  import { isBlank } from "../model/format";
  import { spaceOfTab } from "../model/spaces";

  /*
   * The page menu in a strict room says so, with one way out: turning strict
   * off for this room (its own choice becomes Off). It can only be offered
   * where the Mac takes the room's strict choice; elsewhere the line stays
   * and the room sheet or Settings is where it changes. Nothing reloads.
   */
  let { app }: { app: MobileController } = $props();

  const uid = $props.id();
  const tab = $derived(app.activeTab);
  const space = $derived.by(() => {
    if (!tab || isBlank(tab.url)) return null;
    const id = spaceOfTab(app.library, tab.id);
    return app.library.spaces.find((each) => each.id === id) ?? null;
  });
  const strict = $derived(space?.effective?.strict === true);
  const editable = $derived(app.library.protectionOptions?.includes("strict") === true);

  // The room strict was just turned off in: the line stays, saying so, and
  // takes focus from the button that went.
  let turnedOff = $state<string | null>(null);
  let busy = $state(false);
  let done = $state<HTMLElement | null>(null);

  async function turnOff() {
    const id = space?.id;
    if (!id || busy) return;
    busy = true;
    try {
      if (await app.turnOffStrict(id)) {
        turnedOff = id;
        queueMicrotask(() => done?.focus());
      }
    } finally {
      busy = false;
    }
  }
</script>

{#if space && (strict || turnedOff === space.id)}
  <section class="strict" aria-labelledby={`${uid}-name`}>
    <h3 id={`${uid}-name`}>{copy.strictRoom}</h3>
    {#if strict}
      <p class="help" id={`${uid}-help`}>{copy.strictRoomHelp}</p>
      {#if editable}
        <button
          type="button"
          class="plain"
          aria-describedby={`${uid}-help`}
          aria-busy={busy || undefined}
          onclick={turnOff}
        >
          {copy.strictTurnOff}
        </button>
      {/if}
    {:else}
      <p class="help" tabindex="-1" bind:this={done}>{copy.strictTurnedOff}</p>
    {/if}
  </section>
{/if}

<style>
  .strict {
    display: grid;
    gap: 8px;
    margin: 0 8px 8px;
    padding: 12px 14px;
    border-radius: var(--radius-row);
    background: var(--color-fill);
  }

  h3 {
    margin: 0;
    color: var(--color-text);
    font-size: 1.0625rem;
    font-weight: 600;
  }

  .help {
    margin: 0;
    color: var(--color-muted);
    font-size: 0.8125rem;
    font-weight: 450;
  }

  .help:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: 2px;
  }

  .plain {
    justify-self: start;
    min-height: 44px;
    padding: 0 14px;
    border: 0;
    border-radius: var(--radius-control);
    background: var(--color-field);
    color: var(--color-text);
    font-weight: 600;
  }

  .plain:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: 2px;
  }
</style>
