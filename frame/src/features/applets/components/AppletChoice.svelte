<script lang="ts">
  import { onMount } from "svelte";
  import { appletCopy } from "../lib/copy";

  /*
   * Where another applet opens while applets stand beside the page: beside
   * the page too (when `beside`: the window has room for one more pane), or
   * over the whole window. The keyboard comes to the first choice; Escape
   * puts the choice away.
   */

  let {
    id,
    name,
    beside,
    onpick,
    ondismiss,
  }: {
    id: string;
    name: string;
    beside: boolean;
    onpick: (beside: boolean) => void;
    ondismiss: () => void;
  } = $props();

  let element = $state<HTMLElement>();

  onMount(() => element?.querySelector<HTMLElement>("button")?.focus());

  function escapes(event: KeyboardEvent) {
    if (event.key !== "Escape") return;
    event.preventDefault();
    ondismiss();
  }
</script>

<div
  bind:this={element}
  {id}
  class="applet-choice"
  role="group"
  aria-label={appletCopy.choose(name)}
>
  {#if beside}
    <button
      type="button"
      class="applet-choice-button"
      aria-label={appletCopy.besidePageLabel(name)}
      onkeydown={escapes}
      onclick={() => onpick(true)}
    >
      {appletCopy.besidePage}
    </button>
  {:else}
    <p class="applet-choice-note">{appletCopy.noRoom}</p>
  {/if}
  <button
    type="button"
    class="applet-choice-button"
    aria-label={appletCopy.wholeOpenLabel(name)}
    onkeydown={escapes}
    onclick={() => onpick(false)}
  >
    {appletCopy.wholeOpen}
  </button>
  <button type="button" class="applet-choice-button" onkeydown={escapes} onclick={ondismiss}>
    {appletCopy.cancel}
  </button>
</div>

<style>
  .applet-choice {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    padding: 4px 0 4px 26px;
  }

  .applet-choice-button {
    min-block-size: 44px;
    min-inline-size: 44px;
    padding-inline: 10px;
    border: 1px solid var(--color-border);
    border-radius: var(--radius-row);
    background: transparent;
    color: var(--color-text);
    font: inherit;
    font-size: 12px;
    cursor: default;
  }

  .applet-choice-button:hover,
  .applet-choice-button:focus-visible {
    background: var(--row-hover);
  }

  .applet-choice-button:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: -2px;
  }

  .applet-choice-note {
    flex-basis: 100%;
    margin: 0;
    color: var(--color-muted);
    font-size: 12px;
  }
</style>
