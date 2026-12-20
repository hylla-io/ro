<script lang="ts">
  import { IncognitoIcon } from "@hugeicons/core-free-icons";
  import FavIcon from "$shared/ui/FavIcon";
  import Icon from "$shared/ui/Icon";
  import * as pageIcons from "../icons.svelte";
  import { monogram } from "../model/format";
  import MarkSquare from "./MarkSquare.svelte";

  let {
    item,
    isPrivate = false,
    size = "regular",
  }: {
    item: { title: string; url: string };
    isPrivate?: boolean;
    /** "tile": the icon alone, 44 points, for an Essential (`Tile`). */
    size?: "regular" | "large" | "tile";
  } = $props();

  // The site's icon, which its page decoded into fixed pixels; the chrome
  // never loads a page's image. Until a page has given one, its letter. A
  // private tab shows only that it is private.
  const icon = $derived(isPrivate ? null : pageIcons.forPage(item.url));
  const letter = $derived(monogram(item));
  const big = $derived(size !== "regular");
</script>

<MarkSquare
  {size}
  lit={isPrivate}
  bare={size === "tile" && !isPrivate && !!icon}
  data-private={isPrivate}
  data-icon={icon ? "" : undefined}
>
  {#if isPrivate}<Icon icon={IncognitoIcon} size={big ? 22 : 16} />{:else if icon}<FavIcon
      image={icon.image}
      tone={icon.tone}
      size={size === "tile" ? 44 : size === "large" ? 28 : 18}
      lit
    />{:else if letter}{letter}{:else}<span class="dot"></span>{/if}
</MarkSquare>

<style>
  .dot {
    width: 0.375rem;
    height: 0.375rem;
    border-radius: 50%;
    background: currentcolor;
    opacity: 0.5;
  }
</style>
