<!--
  The bar a screenshot brings: "Report a fault with this picture?", one
  button and a close control. It never takes the focus; it goes by itself
  after a few seconds, but not while the focus or a finger is on it. Its
  words reach VoiceOver through the polite status in MobileApp, which is
  there before the bar is, so it is heard. ro does not get the screenshot:
  the button opens the report sheet, where the person picks it from Photos.
-->
<script lang="ts">
  import { Cancel01Icon } from "@hugeicons/core-free-icons";
  import Icon from "$shared/ui/Icon";
  import type { MobileController } from "../controller.svelte";
  import { copy } from "../copy";

  let { app }: { app: MobileController } = $props();

  function left(event: FocusEvent) {
    const bar = event.currentTarget as HTMLElement;
    if (!(event.relatedTarget instanceof Node && bar.contains(event.relatedTarget)))
      app.holdOffer(false);
  }
</script>

<div
  class="offer"
  role="group"
  aria-label={copy.screenshotOffer}
  onfocusin={() => app.holdOffer(true)}
  onfocusout={left}
  onpointerdown={() => app.holdOffer(true)}
  onpointerup={() => app.holdOffer(false)}
  onpointercancel={() => app.holdOffer(false)}
>
  <p>{copy.screenshotOffer}</p>
  <button type="button" class="accept" onclick={() => app.reportScreenshot()}>
    {copy.screenshotReport}
  </button>
  <button
    type="button"
    class="close"
    aria-label={copy.screenshotClose}
    onclick={() => app.closeOffer()}
  >
    <Icon icon={Cancel01Icon} size={18} />
  </button>
</div>

<style>
  .offer {
    flex: 1;
    display: flex;
    align-items: center;
    gap: 4px;
    min-height: 44px;
    margin: 0 8px;
    padding: 0 0 0 16px;
    pointer-events: auto;
    border-radius: var(--radius-control);
    background: var(--color-lit);
    color: var(--color-on-lit);
    animation: offer-in var(--motion-base, 200ms) var(--ease-out, ease-out);
  }

  p {
    flex: 1;
    min-width: 0;
    margin: 0;
    font-size: 0.9375rem;
    font-weight: 550;
  }

  button {
    flex: none;
    min-width: 44px;
    min-height: 44px;
    border: 0;
    border-radius: var(--radius-control);
    background: transparent;
    color: inherit;
    font: inherit;
    font-size: 0.9375rem;
  }

  .accept {
    padding: 0 12px;
    font-weight: 650;
    text-decoration: underline;
    text-underline-offset: 3px;
  }

  .close {
    display: grid;
    place-items: center;
  }

  button:focus-visible {
    outline: 2px solid var(--color-on-lit);
    outline-offset: -4px;
  }

  @keyframes offer-in {
    from {
      opacity: 0;
      transform: translateY(6px);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .offer {
      animation: none;
    }
  }

  @media (forced-colors: active) {
    .offer {
      border: 1px solid CanvasText;
    }
  }
</style>
