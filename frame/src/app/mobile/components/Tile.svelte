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
    /** The visible name under the mark, cut to one line. */
    title: string;
    /** The tile whose page or applet is in front. */
    active?: boolean;
    /** The icon square: a site's mark, or an applet's. */
    mark: Snippet;
    /** A small dot in the corner, such as "not synced yet". */
    badge?: Snippet;
  } = $props();
</script>

<!-- One tile of a grid: an Essential, or an applet. Its mark is a 44-point
     square, its name a line under it; the whole tile is the target. Put it in
     a `ul.tile-grid`, one `li` each. -->
<button type="button" class="tile" data-active={active} {...rest}>
  {@render mark()}
  <span class="title">{title}</span>
  {@render badge?.()}
</button>

<style>
  :global(ul.tile-grid) {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(4.25rem, 1fr));
    gap: 6px;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .tile {
    position: relative;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 4px;
    box-sizing: border-box;
    width: 100%;
    min-width: 0;
    min-height: 4.5rem;
    padding: 6px 2px;
    border: 0;
    border-radius: var(--radius-row);
    background: var(--color-fill);
    color: var(--color-label-secondary);
    font-size: 0.6875rem;
    text-align: center;
    -webkit-touch-callout: none;
  }

  .tile[data-active="true"] {
    background: var(--row-active);
    box-shadow: var(--row-rim);
    color: var(--color-text);
  }

  .tile:active {
    background: var(--row-pressed);
  }

  .title {
    flex: none;
    min-width: 0;
    max-width: 100%;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  @media (forced-colors: active) {
    .tile[data-active="true"] {
      outline: 2px solid Highlight;
    }
  }
</style>
