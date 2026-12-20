<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLButtonAttributes } from "svelte/elements";

  let {
    title,
    active = false,
    mark,
    badge,
    ...rest
  }: Omit<HTMLButtonAttributes, "title"> & {
    /** The page's title or the applet's name: a pointer's tooltip. The
     *  accessible name is the caller's `aria-label`, as no text shows. */
    title: string;
    /** The tile whose page or applet is in front. */
    active?: boolean;
    /** The icon itself: a site's mark, or an applet's. */
    mark: Snippet;
    /** A small dot in the corner, such as "not synced yet". */
    badge?: Snippet;
  } = $props();
</script>

<!-- One tile of a grid: an Essential, or an applet. Only its icon shows, at
     44 points, with no ground and no name under it: names are for tabs. The
     target is the 56-point square around the icon; a state layer shows on a
     press and on the one in front, never at rest. Put it in a
     `ul.tile-grid`, one `li` each; give it an `aria-label`. -->
<button type="button" class="tile" data-active={active} {title} {...rest}>
  {@render mark()}
  {@render badge?.()}
</button>

<style>
  :global(ul.tile-grid) {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(3.5rem, 1fr));
    justify-items: center;
    gap: 4px;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .tile {
    position: relative;
    display: grid;
    place-items: center;
    box-sizing: border-box;
    width: 3.5rem;
    height: 3.5rem;
    padding: 0;
    border: 0;
    border-radius: var(--radius-row);
    background: transparent;
    color: var(--color-text);
    -webkit-touch-callout: none;
  }

  .tile[data-active="true"] {
    background: var(--row-active);
    box-shadow: var(--row-rim);
  }

  .tile:active {
    background: var(--row-pressed);
  }

  @media (forced-colors: active) {
    .tile[data-active="true"] {
      outline: 2px solid Highlight;
    }
  }
</style>
