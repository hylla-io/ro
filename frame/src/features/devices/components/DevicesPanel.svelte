<script lang="ts">
  import "$shared/ui/Menu/popover.css";
  import type { Snippet } from "svelte";
  import type { HTMLButtonAttributes } from "svelte/elements";
  import { Popover } from "bits-ui";
  import { layoutAnchor } from "$shared/ui/Menu/anchor";
  import { menuMaterialFor } from "$shared/ui/Menu/material";
  import DeviceTabs, { type DevicesKit } from "./DeviceTabs.svelte";

  let {
    open = $bindable(false),
    trigger = $bindable(null),
    glyph,
    kit,
  }: {
    open?: boolean;
    trigger?: HTMLElement | null;
    /** The glyph as the always-loaded button draws it, so it looks the same. */
    glyph: Snippet<[HTMLButtonAttributes]>;
    /** The devices and their words, from the button: see DeviceTabs. */
    kit: DevicesKit;
  } = $props();

  const uid = $props.id();

  // The popover moves focus into the panel as it opens. Its focus scope can
  // start again while the panel stays open (the content's ref is attached
  // anew as the panel is laid out again), and each start would pull focus
  // back to the first row from wherever the keyboard is: only the first
  // move of each opening goes through.
  let placed = false;
  $effect(() => {
    if (!open) placed = false;
  });
  function onOpenAutoFocus(event: Event) {
    if (placed) event.preventDefault();
    placed = true;
  }
</script>

<!-- The devices panel, loaded on demand: the popover and the device list. -->
<Popover.Root bind:open>
  <Popover.Trigger bind:ref={trigger}>
    {#snippet child({ props })}
      {@render glyph(props as HTMLButtonAttributes)}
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
      {onOpenAutoFocus}
    >
      <!-- The panel itself carries the id and the role, so the glyph can
           name what it controls; the outer layer only positions it. -->
      {#snippet child({ props, wrapperProps })}
        <div {...wrapperProps}>
          <div {...props} id={`${uid}-panel`} role="dialog" aria-labelledby={`${uid}-heading`}>
            <h2 id={`${uid}-heading`} class="devices-heading">{kit.copy.heading}</h2>
            <div class="devices-scroll">
              <DeviceTabs {kit} onopen={() => (open = false)} />
            </div>
          </div>
        </div>
      {/snippet}
    </Popover.Content>
  </Popover.Portal>
</Popover.Root>

<style>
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
</style>
