<script lang="ts">
  import type { AppletInfo } from "../ipc";
  import { appletMarkOf } from "../model/applets";
  import MarkSquare from "./MarkSquare.svelte";
  import SpaceMark from "./SpaceMark.svelte";

  let {
    applet,
    image,
    size = 18,
    letterSize = size,
    tile = false,
  }: {
    applet: Pick<AppletInfo, "name" | "iconChoice">;
    /** The applet's own icon, a data: URL native gave, or null. */
    image: string | null;
    /** The image's width and height. */
    size?: number;
    /** The picked symbol's or the letter's box, when it should differ from the image's. */
    letterSize?: number;
    /** In a tile (`Tile`): the first letter alone gets a ground to be read on. */
    tile?: boolean;
  } = $props();

  /** The image that did not decode: its letter shows instead. */
  let failed = $state<string | null>(null);
  const mark = $derived(appletMarkOf(applet, image !== failed ? image : null));
  /** No image and no picked symbol or emoji: its first letter. */
  const letter = $derived("look" in mark && !mark.look.icon);
</script>

<!-- The icon picked for an applet, its own icon, or its first letter, in the
     tile style of a space's mark; decoration only, as the applet's name
     always goes with it. Its own icon is only ever an image: an SVG in an
     img runs no script and loads nothing. -->
{#if "image" in mark}
  <img
    class="applet-mark"
    src={mark.image}
    alt=""
    aria-hidden="true"
    draggable="false"
    width={size}
    height={size}
    style:border-radius={`${Math.max(4, Math.round(size * 0.28))}px`}
    onerror={() => (failed = image)}
  />
{:else if tile && letter}
  <MarkSquare size="tile">
    <SpaceMark space={{ name: applet.name, look: mark.look }} size={letterSize} />
  </MarkSquare>
{:else}
  <SpaceMark space={{ name: applet.name, look: mark.look }} size={letterSize} />
{/if}

<style>
  .applet-mark {
    display: block;
    flex: none;
    object-fit: contain;
  }
</style>
