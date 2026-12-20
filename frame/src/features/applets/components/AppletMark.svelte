<script lang="ts">
  import type { AppletLook } from "$shared/ipc/bindings";
  import { SpaceGlyph, firstGrapheme } from "$features/tabs";
  import { markOf } from "../lib/look";
  import { ownIcon } from "../lib/icons.svelte";

  /*
   * What stands for an applet, as a space's mark stands for a space: the
   * mark picked for it here, else its own icon (an image, never markup),
   * else its first letter in the space tile's ink.
   */
  let {
    name,
    look,
    size = 16,
  }: { name: string; look: AppletLook | null | undefined; size?: number } = $props();

  /** The image that did not decode: its letter shows instead. */
  let failed = $state<string | null>(null);
  const own = $derived(ownIcon(name));
  const mark = $derived(markOf(name, look, own !== failed ? own : null, firstGrapheme));
</script>

{#if mark.kind === "chosen"}<SpaceGlyph
    icon={mark.icon}
    color={mark.color}
    {size}
  />{:else if mark.kind === "own"}<img
    class="applet-own"
    src={mark.src}
    alt=""
    width={size}
    height={size}
    draggable="false"
    data-applet-mark="own"
    onerror={() => (failed = own)}
  />{:else}<span
    class="applet-letter"
    data-space-hue={mark.color}
    data-applet-mark="letter"
    style:--mark-size={`${size}px`}
    aria-hidden="true"
  >
    {mark.text}
  </span>{/if}

<style>
  .applet-own {
    flex: none;
    border-radius: 4px;
    object-fit: contain;
  }

  .applet-letter {
    display: grid;
    flex: none;
    place-items: center;
    inline-size: var(--mark-size);
    block-size: var(--mark-size);
    color: var(--space-ink);
    font-size: var(--text-body);
    font-weight: 600;
    line-height: 1;
  }
</style>
