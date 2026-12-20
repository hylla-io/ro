<script lang="ts">
  import Icon from "$shared/ui/Icon";
  import { copy } from "../copy";
  import type { SpaceIcon } from "../ipc";
  import { SPACE_COLORS, SPACE_SYMBOLS } from "../model/spaces";

  /*
   * The colour and icon choices of a space's look: the hues, then no icon,
   * the emoji set on the Mac while it is the one picked, and the curated
   * symbols. The space sheet and the applet icon sheet both pick with it.
   */
  let {
    color = $bindable(0),
    icon = $bindable(null),
    noneLabel = copy.noIcon,
  }: {
    /** The hue, 0 to 9; 0 is none. */
    color?: number;
    icon?: SpaceIcon | null;
    /** What picking no mark means here: none for a space, its own for an applet. */
    noneLabel?: string;
  } = $props();

  const symbol = $derived(icon && "symbol" in icon ? icon.symbol : null);
  const emoji = $derived(icon && "emoji" in icon ? icon.emoji : null);
</script>

<fieldset>
  <legend>{copy.spaceColor}</legend>
  <div class="choices">
    {#each Array.from({ length: SPACE_COLORS }, (_, at) => at) as hue (hue)}
      <button
        type="button"
        class="swatch"
        data-hue={hue}
        aria-pressed={color === hue}
        aria-label={hue === 0 ? copy.noColor : copy.colorN(hue)}
        onclick={() => (color = hue)}
      ></button>
    {/each}
  </div>
</fieldset>

<fieldset>
  <legend>{copy.spaceIcon}</legend>
  <div class="choices">
    <button
      type="button"
      class="glyph"
      aria-pressed={icon === null}
      aria-label={noneLabel}
      onclick={() => (icon = null)}
    >
      –
    </button>
    {#if emoji}
      <button type="button" class="glyph" aria-pressed="true" aria-label={copy.keepsEmoji}>
        {emoji}
      </button>
    {/if}
    {#each SPACE_SYMBOLS as glyph, at (at)}
      <button
        type="button"
        class="glyph"
        aria-pressed={symbol === at}
        aria-label={copy.iconN(at + 1)}
        onclick={() => (icon = { symbol: at })}
      >
        <Icon icon={glyph} size={18} />
      </button>
    {/each}
  </div>
</fieldset>

<style>
  fieldset {
    margin: 0;
    padding: 0;
    border: 0;
  }

  legend {
    margin-bottom: 6px;
    padding: 0;
    color: var(--color-muted);
    font-size: 0.8125rem;
    font-weight: 600;
  }

  .choices {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }

  .swatch,
  .glyph {
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: transparent;
    color: var(--color-text);
  }

  .glyph {
    border-radius: var(--radius-row);
    background: var(--color-fill);
  }

  .swatch::before {
    content: "";
    width: 1.625rem;
    height: 1.625rem;
    border-radius: 50%;
    background: var(--swatch, var(--color-fill-strong));
    box-shadow: inset 0 0 0 1px var(--color-border);
  }

  .swatch[aria-pressed="true"],
  .glyph[aria-pressed="true"] {
    box-shadow: 0 0 0 2px var(--color-lit);
  }

  .swatch[data-hue="1"] {
    --swatch: var(--avatar-1-top);
  }

  .swatch[data-hue="2"] {
    --swatch: var(--avatar-2-top);
  }

  .swatch[data-hue="3"] {
    --swatch: var(--avatar-3-top);
  }

  .swatch[data-hue="4"] {
    --swatch: var(--avatar-4-top);
  }

  .swatch[data-hue="5"] {
    --swatch: var(--avatar-5-top);
  }

  .swatch[data-hue="6"] {
    --swatch: var(--avatar-6-top);
  }

  .swatch[data-hue="7"] {
    --swatch: var(--avatar-7-top);
  }

  .swatch[data-hue="8"] {
    --swatch: var(--avatar-8-top);
  }

  .swatch[data-hue="9"] {
    --swatch: var(--avatar-9-top);
  }

  @media (forced-colors: active) {
    .swatch[aria-pressed="true"],
    .glyph[aria-pressed="true"] {
      outline: 2px solid Highlight;
    }
  }
</style>
