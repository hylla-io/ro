<script lang="ts">
  import * as m from "$shared/i18n/messages";
  import { UnavailableIcon } from "@hugeicons/core-free-icons";
  import type { SpaceIconView } from "$shared/ipc/bindings";
  import Icon from "$shared/ui/Icon";
  import { untrack } from "svelte";
  import "./space-hue.css";
  import { SPACE_COLORS, SPACE_SYMBOLS, emojiOf } from "../lib/space-look";

  /*
   * A space's mark and hue as a person picks them: an emoji typed in, one of
   * the curated symbols, or none, and one of the avatar hues. Each pick is
   * handed to the owner at once; the owner keeps the value. Applets wear the
   * same marks, so their picker is this one too: `noneLabel` names what
   * the empty choice means there.
   */
  let {
    icon,
    color,
    onicon,
    oncolor,
    noneLabel,
  }: {
    icon: SpaceIconView | null;
    color: number;
    onicon: (icon: SpaceIconView | null) => void;
    oncolor: (color: number) => void;
    /** What choosing no symbol means; a space's own words by default. */
    noneLabel?: string;
  } = $props();

  const uid = $props.id();
  const none = $derived(noneLabel ?? m.space_icon_none());
  // The field keeps what was typed; it starts from the mark the owner had.
  let emoji = $state(untrack(() => (icon?.kind === "emoji" ? icon.text : "")));

  function typeEmoji(text: string) {
    emoji = text;
    const found = emojiOf(text);
    if (found) onicon({ kind: "emoji", text: found });
  }
</script>

<div class="look" data-space-hue={color}>
  <div class="group" role="radiogroup" aria-labelledby={`${uid}-icon`}>
    <div class="group-head">
      <span id={`${uid}-icon`}>{m.space_icon()}</span>
      <input
        class="emoji-field"
        value={emoji}
        oninput={(event) => typeEmoji(event.currentTarget.value)}
        onfocus={() => icon?.kind !== "emoji" && emojiOf(emoji) && typeEmoji(emoji)}
        placeholder={m.space_emoji_short()}
        aria-label={m.space_emoji_placeholder()}
        data-on={icon?.kind === "emoji" || undefined}
        maxlength={16}
      />
    </div>
    <div class="symbols">
      <button
        type="button"
        role="radio"
        class="symbol symbol-none"
        aria-checked={icon === null}
        aria-label={none}
        title={none}
        onclick={() => onicon(null)}
      >
        <Icon icon={UnavailableIcon} size={15} strokeWidth={1.6} />
      </button>
      {#each SPACE_SYMBOLS as symbol, index (index)}
        <button
          type="button"
          role="radio"
          class="symbol"
          aria-checked={icon?.kind === "symbol" && icon.index === index}
          aria-label={m.space_symbol({ index: String(index + 1) })}
          onclick={() => onicon({ kind: "symbol", index })}
        >
          <Icon icon={symbol} size={15} strokeWidth={1.8} />
        </button>
      {/each}
    </div>
  </div>

  <div class="group" role="radiogroup" aria-labelledby={`${uid}-color`}>
    <div class="group-head"><span id={`${uid}-color`}>{m.space_color()}</span></div>
    <div class="colors">
      {#each Array.from({ length: SPACE_COLORS }, (_, hue) => hue) as hue (hue)}
        <button
          type="button"
          role="radio"
          class="color"
          data-space-hue={hue}
          aria-checked={color === hue}
          aria-label={m.space_color_index({ index: String(hue + 1) })}
          onclick={() => oncolor(hue)}
        ></button>
      {/each}
    </div>
  </div>
</div>

<style>
  .look {
    display: flex;
    flex-direction: column;
    gap: 14px;
    min-width: 0;
  }

  .group {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }

  .group-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-height: 20px;
    padding-inline: 2px;
    color: var(--color-faint);
    font-size: var(--text-caption);
    font-weight: 550;
    letter-spacing: 0.01em;
  }

  .emoji-field {
    width: 64px;
    height: 20px;
    padding-inline: 8px;
    border: 0;
    border-radius: var(--radius-capsule);
    background: var(--row-hover);
    color: var(--color-text);
    font: inherit;
    font-size: var(--text-label);
    text-align: center;
    outline: none;
  }

  .emoji-field::placeholder {
    color: var(--color-faint);
  }

  .emoji-field:focus {
    background: var(--row-active);
  }

  .emoji-field[data-on] {
    background: var(--row-active);
    box-shadow: inset 0 0 0 1px var(--space-hue);
  }

  .symbols {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(24px, 1fr));
    gap: 1px;
  }

  .symbol {
    display: grid;
    height: 26px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-inset);
    background: transparent;
    color: var(--color-muted);
    place-items: center;
    transition:
      background-color var(--motion-instant) var(--ease-out),
      color var(--motion-instant) var(--ease-out);
  }

  .symbol-none {
    color: var(--color-faint);
  }

  .symbol:hover,
  .symbol:focus-visible {
    outline: none;
    background: var(--row-hover);
    color: var(--color-text);
  }

  .symbol[aria-checked="true"] {
    background: var(--row-active);
    color: var(--space-ink);
  }

  .symbol-none[aria-checked="true"] {
    color: var(--color-text);
  }

  .colors {
    display: flex;
    justify-content: space-between;
    gap: 4px;
    padding-inline: 3px;
  }

  .color {
    flex: 0 1 16px;
    min-width: 10px;
    aspect-ratio: 1;
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: var(--space-hue);
    outline: 1.5px solid transparent;
    outline-offset: 2px;
    transition:
      scale var(--motion-fast) var(--ease-spring),
      outline-color var(--motion-fast) var(--ease-out);
  }

  .color[data-space-hue="0"] {
    background: var(--avatar-0-top);
  }

  .color:hover {
    scale: 1.12;
  }

  .color[aria-checked="true"] {
    outline-color: var(--space-hue);
  }

  .color[data-space-hue="0"][aria-checked="true"] {
    outline-color: var(--avatar-0-top);
  }

  .color:focus-visible {
    outline-color: var(--color-text);
  }

  @media (prefers-reduced-motion: reduce) {
    .color {
      transition: none;
    }
  }

  @media (forced-colors: active) {
    .color[aria-checked="true"] {
      outline-color: Highlight;
    }
  }
</style>
