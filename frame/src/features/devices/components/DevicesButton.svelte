<script lang="ts">
  import "$shared/ui/Menu/popover.css";
  import { Popover } from "bits-ui";
  import { ComputerPhoneSyncIcon } from "@hugeicons/core-free-icons";
  import { devices, devicesCopy as copy } from "$domain/devices";
  import { tabs } from "$domain/tabs";
  import Icon from "$shared/ui/Icon";
  import { layoutAnchor } from "$shared/ui/Menu/anchor";
  import { menuMaterialFor } from "$shared/ui/Menu/material";
  import DeviceTabs from "./DeviceTabs.svelte";

  // The list stays current for as long as the button is in the column, so
  // the panel opens on what the other devices have open now.
  $effect(() => devices.watch());

  const uid = $props.id();
  let open = $state(false);
  let trigger = $state<HTMLElement | null>(null);
  // Only the shared profile's windows show other devices: a private window
  // keeps to itself, and another profile is not the one they share.
  const shared = $derived(devices.shares(tabs.profile()?.id));
  $effect(() => {
    if (!shared) open = false;
  });
</script>

<!--
  The tabs open on the other devices, one glyph beside the plus: the list
  takes no room in the column until it is asked for.
-->
{#if shared}
  <Popover.Root bind:open>
    <Popover.Trigger bind:ref={trigger}>
      {#snippet child({ props })}
        <button
          {...props}
          type="button"
          class="devices-button"
          title={copy.groupLabel}
          aria-label={copy.groupLabel}><Icon icon={ComputerPhoneSyncIcon} size={16} /></button
        >
      {/snippet}
    </Popover.Trigger>
    <Popover.Portal>
      <Popover.Content
        data-menu-material={menuMaterialFor(trigger)}
        class="ui-menu ui-popover devices-panel"
        side="bottom"
        align="end"
        sideOffset={6}
        collisionPadding={12}
        customAnchor={layoutAnchor(trigger)}
      >
        <!-- The panel itself carries the id and the role, so the glyph can
             name what it controls; the outer layer only positions it. -->
        {#snippet child({ props, wrapperProps })}
          <div {...wrapperProps}>
            <div {...props} id={`${uid}-panel`} role="dialog" aria-labelledby={`${uid}-heading`}>
              <h2 id={`${uid}-heading`} class="devices-heading">{copy.heading}</h2>
              <div class="devices-scroll">
                <DeviceTabs onopen={() => (open = false)} />
              </div>
            </div>
          </div>
        {/snippet}
      </Popover.Content>
    </Popover.Portal>
  </Popover.Root>
{/if}

<style>
  /* The plus's twin beside it: the same round footprint and quiet glyph,
     shown as the pinned extensions beside it are: with the pointer in the
     column after a beat, at once over the row, and always while it holds
     focus or its panel is open. */
  .devices-button {
    display: grid;
    flex: none;
    width: 30px;
    height: 30px;
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: transparent;
    color: var(--color-muted);
    cursor: default;
    place-items: center;
    opacity: 0;
    transition:
      opacity var(--motion-slow) var(--ease-smooth),
      background-color var(--motion-fast) var(--ease-out),
      color var(--motion-fast) var(--ease-out);
  }

  .devices-button:hover,
  .devices-button[data-state="open"] {
    background: var(--row-hover);
    color: var(--color-text);
  }

  /* Held up while its panel is open or it has focus, wherever the pointer is. */
  .devices-button[data-state="open"] {
    opacity: 1;
  }

  .devices-button:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: -2px;
    background: var(--row-hover);
    color: var(--color-text);
    opacity: 1;
  }

  /* Only the reveal waits; the hover wash answers at once. */
  :global(.browser-sidebar[data-pointer-in="true"]) .devices-button {
    opacity: 1;
    transition-delay: 120ms, 0ms, 0ms;
  }

  :global(.browser-sidebar[data-peek]) .devices-button,
  :global(.browser-sidebar[data-pointer-in="true"] .space-bar:hover) .devices-button,
  :global(.browser-sidebar[data-pointer-in="true"] .new-tab-slot:hover) .devices-button {
    opacity: 1;
    transition-delay: 0ms;
  }

  /* A panel of rows that scrolls inside itself and never runs past the window. */
  :global(.devices-panel) {
    display: flex;
    flex-direction: column;
    width: min(300px, calc(100vw - 24px));
    max-height: min(480px, var(--bits-floating-available-height, 480px));
    padding: 6px;
  }

  .devices-heading {
    flex: none;
    margin: 0;
    padding: 6px 8px 4px;
    color: var(--color-muted);
    font-size: var(--text-label);
    font-weight: 500;
  }

  .devices-scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    overscroll-behavior: contain;
  }

  @media (prefers-reduced-motion: reduce) {
    .devices-button {
      transition: none;
    }
  }

  @media (forced-colors: active) {
    .devices-button:focus-visible {
      outline-color: Highlight;
    }
  }
</style>
