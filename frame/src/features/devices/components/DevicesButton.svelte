<script lang="ts">
  import type { HTMLButtonAttributes } from "svelte/elements";
  import { tick } from "svelte";
  import { ComputerPhoneSyncIcon } from "@hugeicons/core-free-icons";
  import {
    deviceShape,
    devices,
    devicesCopy as copy,
    FIRST_ROWS,
    groupBySpace,
    hostOf,
    isLive,
    seenAgo,
  } from "$domain/devices";
  import { tabs } from "$domain/tabs";
  import Icon from "$shared/ui/Icon";
  import type { DevicesKit } from "./DeviceTabs.svelte";

  type PanelModule = typeof import("./DevicesPanel.svelte");

  let {
    loadPanel = () => import("./DevicesPanel.svelte"),
  }: {
    /** The panel and its popover machinery: not part of the window's first
     *  load, they arrive as the pointer or the focus reaches the glyph. */
    loadPanel?: () => Promise<PanelModule>;
  } = $props();

  // The list stays current for as long as the button is in the column, so
  // the panel opens on what the other devices have open now.
  $effect(() => devices.watch());

  // The panel imports nothing of the devices module: it reads it from here.
  const kit: DevicesKit = $derived({
    list: devices.list(),
    copy,
    FIRST_ROWS,
    groupBySpace,
    hostOf,
    isLive,
    deviceShape,
    seenAgo,
  });

  let open = $state(false);
  let trigger = $state<HTMLElement | null>(null);
  let plainFocused = false;
  let Panel = $state<PanelModule["default"] | null>(null);
  let loading: Promise<void> | null = null;
  // Only the shared profile's windows show other devices: a private window
  // keeps to itself, and another profile is not the one they share.
  const shared = $derived(devices.shares(tabs.profile()?.id));
  $effect(() => {
    if (!shared) open = false;
  });

  /** Fetches the panel once; a failed fetch is tried again on the next ask. */
  function load(): Promise<void> {
    loading ??= loadPanel().then(
      async (module) => {
        // The glyph is drawn anew as the popover's trigger: focus it held
        // moves with it, so the keyboard never loses its place.
        const focused = plainFocused;
        Panel = module.default;
        await tick();
        if (focused) trigger?.focus();
      },
      () => {
        loading = null;
      },
    );
    return loading;
  }

  /** The first press: open as soon as the panel is here, with no second press. */
  function press() {
    void load().then(() => {
      if (Panel && shared) open = true;
    });
  }
</script>

<!--
  The tabs open on the other devices, one glyph beside the plus: the list
  takes no room in the column until it is asked for, and its code no room
  in the window's first load.
-->
{#snippet glyph(props: HTMLButtonAttributes)}
  <button
    {...props}
    type="button"
    class="devices-button"
    title={copy.groupLabel}
    aria-label={copy.groupLabel}
  >
    <Icon icon={ComputerPhoneSyncIcon} size={16} />
  </button>
{/snippet}

{#if shared}
  {#if Panel}
    <Panel bind:open bind:trigger {glyph} {kit} />
  {:else}
    <!-- The same glyph, closed, until the popover is here to take it over. -->
    {@render glyph({
      "aria-haspopup": "dialog",
      "aria-expanded": "false",
      "data-state": "closed",
      onpointerenter: () => void load(),
      onfocus: () => {
        plainFocused = true;
        void load();
      },
      onblur: () => (plainFocused = false),
      onclick: press,
    })}
  {/if}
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
