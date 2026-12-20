<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";

  let {
    size = "regular",
    lit = false,
    bare = false,
    children,
    ...rest
  }: HTMLAttributes<HTMLSpanElement> & {
    /** 28 points in a row; 44 for a tab's picture; 44 with no ground in a tile. */
    size?: "regular" | "large" | "tile";
    /** Drawn in the accent, as a private tab is. */
    lit?: boolean;
    /** No ground: a site's own icon in a tile stands on its own. A letter
     *  keeps its ground, or it would float unreadable on the sidebar. */
    bare?: boolean;
    children: Snippet;
  } = $props();
</script>

<!-- The rounded square a mark sits in: a site's icon or letter, or an
     applet's. Decoration only, as a name always goes with it. -->
<span
  class="mark"
  data-size={size}
  data-lit={lit || undefined}
  data-bare={bare || undefined}
  aria-hidden="true"
  {...rest}
>
  {@render children()}
</span>

<style>
  .mark {
    display: inline-grid;
    place-items: center;
    flex: none;
    width: 1.75rem;
    height: 1.75rem;
    border-radius: var(--radius-inset);
    background: var(--color-fill-strong);
    color: var(--color-text);
    font-size: 0.8125rem;
    font-weight: 650;
    line-height: 1;
  }

  .mark:is([data-size="large"], [data-size="tile"]) {
    width: 2.75rem;
    height: 2.75rem;
    border-radius: var(--radius-row);
    font-size: 1.125rem;
  }

  .mark[data-size="tile"] {
    font-size: 1.25rem;
  }

  .mark[data-bare] {
    background: transparent;
  }

  /* A site's icon drawn large keeps a site icon's soft corner. */
  .mark[data-size="tile"] :global(.favicon-plate > canvas) {
    border-radius: var(--radius-inset);
  }

  .mark[data-lit] {
    background: var(--color-lit);
    color: var(--color-on-lit);
  }
</style>
