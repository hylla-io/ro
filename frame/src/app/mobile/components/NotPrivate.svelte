<script lang="ts">
  import type { MobileController } from "../controller.svelte";
  import { copy } from "../copy";

  /*
   * ro's notice in place of a page without https, where the tab's room warns
   * first: what it is, one sentence why, and two buttons. "Go back" has the
   * focus when the notice opens; "Open anyway" allows the host in this room
   * until ro closes. Both are at least 44 points tall. Focus moves once,
   * with no motion.
   */
  let { app, id, url }: { app: MobileController; id: string; url: string } = $props();
  const uid = $props.id();
  let back = $state<HTMLButtonElement | null>(null);

  const host = $derived.by(() => {
    try {
      return new URL(url).hostname || url;
    } catch {
      return url;
    }
  });

  $effect(() => {
    back?.focus();
  });
</script>

<section class="not-private" aria-labelledby={`${uid}-title`} data-not-private={url}>
  <h2 id={`${uid}-title`}>{copy.notPrivateTitle}</h2>
  <p id={`${uid}-body`}>{copy.notPrivateBody}</p>
  <p class="host">{host}</p>
  <button
    bind:this={back}
    type="button"
    class="back"
    aria-describedby={`${uid}-body`}
    onclick={() => void app.leaveNotPrivate(id)}
  >
    {copy.notPrivateGoBack}
  </button>
  <button
    type="button"
    class="open"
    aria-describedby={`${uid}-open`}
    onclick={() => void app.openNotPrivate(id)}
  >
    {copy.notPrivateOpen}
  </button>
  <p id={`${uid}-open`} class="help">{copy.notPrivateOpenHelp(host)}</p>
</section>

<style>
  .not-private {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    height: 100%;
    padding: 24px;
    box-sizing: border-box;
    color: var(--color-text);
    text-align: center;
  }

  h2 {
    margin: 0;
    font-size: 1.25rem;
    font-weight: 650;
  }

  p {
    margin: 0;
    max-width: 28rem;
    color: var(--color-muted);
  }

  .host {
    overflow-wrap: anywhere;
    color: var(--color-text);
    font-size: 0.875rem;
  }

  button {
    min-height: 44px;
    min-width: 44px;
    padding: 0 22px;
    border: 0;
    border-radius: var(--radius-control);
    font-size: 1rem;
    font-weight: 600;
  }

  button:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: 2px;
  }

  .back {
    margin-top: 8px;
    background: var(--color-lit);
    color: var(--color-on-lit);
  }

  .open {
    background: transparent;
    color: var(--color-text);
    text-decoration: underline;
  }

  .help {
    font-size: 0.875rem;
  }
</style>
