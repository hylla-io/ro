<script lang="ts">
  import { tick } from "svelte";
  import type { MobileController } from "../controller.svelte";
  import { copy } from "../copy";
  import type { Transport } from "../ipc";
  import { appletNameOf } from "../model/applets";
  import { hostOf, isBlank, titleOf } from "../model/format";
  import { waitsForSignIns } from "../model/spaces";
  import NotPrivate from "./NotPrivate.svelte";
  import StartPage from "./StartPage.svelte";
  import LiveText from "$shared/ui/LiveText";

  /*
   * The panes the chrome draws itself, while panes show on iPad: a start page
   * or a failed load, each inside its own pane's rect. A pane that shows a
   * page has a native page view over this, so nothing is drawn for it. The
   * focused pane's start page is the live one; another pane shows what it
   * holds, and one button that makes it the focused pane and gives its live
   * content the keyboard. Tab only passing through a pane leaves the focused
   * pane as it is. The boxes follow the panes' reading order, so Tab and
   * VoiceOver meet them in layout order.
   */
  let {
    app,
    transport,
    area,
  }: {
    app: MobileController;
    transport: Transport;
    /** The page slot's rect in the window: native's rects are window points. */
    area: { x: number; y: number; width: number; height: number };
  } = $props();

  let host: HTMLElement | undefined = $state();
  /** The pane its button focused, which takes the keyboard once it is focused. */
  let entering = $state<string | null>(null);

  /** Native holds page loads until blocking's rule list is attached. */
  const blockerPreparing = $derived(
    app.state.blocker === "preparing" && app.state.settings.contentBlocking,
  );

  const boxes = $derived.by(() => {
    const split = app.split;
    if (!split?.shown) return [];
    return (split.rects ?? []).flatMap((pane) => {
      const tab = app.state.tabs.find((each) => each.id === pane.id);
      if (!tab) return [];
      // Only the part of the pane the bars and the sidebar leave free: the
      // whole-screen layout lays the panes under them.
      const left = Math.max(pane.x, area.x);
      const top = Math.max(pane.y, area.y);
      const right = Math.min(pane.x + pane.width, area.x + area.width);
      const bottom = Math.min(pane.y + pane.height, area.y + area.height);
      if (right - left < 1 || bottom - top < 1) return [];
      const rect = { x: left - area.x, y: top - area.y, width: right - left, height: bottom - top };
      const blank = isBlank(tab.url);
      // A pane whose space's sign-ins this device lacks has no page view:
      // it says why instead.
      const waiting = !blank && waitsForSignIns(app.library, tab.id);
      const failure = blank || waiting ? null : (tab.error ?? null);
      // A page without https its room warns about: native hides its view,
      // and the pane shows ro's notice.
      const notPrivate = waiting ? null : (tab.notPrivate ?? null);
      // A page that waits for ad and tracker blocking has its view hidden
      // by native: the pane says why instead.
      const held =
        !blank && !waiting && failure === null && notPrivate === null && blockerPreparing;
      if (!blank && !waiting && failure === null && notPrivate === null && !held) return [];
      const name = blank
        ? copy.newTabPane
        : (appletNameOf(tab.url) ?? titleOf(tab, hostOf(tab.url)));
      return [
        {
          rect,
          tab,
          blank,
          waiting,
          held,
          failure,
          notPrivate,
          name,
          focused: tab.id === app.state.activeId,
        },
      ];
    });
  });

  /** The pane's button makes it the focused pane. */
  function enter(id: string) {
    if (id === app.state.activeId) return;
    entering = id;
    void app.activate(id);
  }

  // Once the pane its button chose is focused, its live content takes the
  // keyboard where the placeholder had it.
  $effect(() => {
    const id = entering;
    if (!id || app.state.activeId !== id) return;
    entering = null;
    void tick().then(() => {
      const box = host?.querySelector<HTMLElement>(`[data-pane="${CSS.escape(id)}"]`);
      const first = box?.querySelector<HTMLElement>("button, a[href], input, [tabindex='0']");
      (first ?? box)?.focus();
    });
  });
</script>

<div class="panes" bind:this={host}>
  {#each boxes as box (box.tab.id)}
    <section
      class="pane"
      data-pane={box.tab.id}
      data-focused={box.focused}
      aria-label={copy.paneLabel(box.name)}
      tabindex="-1"
      style:left="{box.rect.x}px"
      style:top="{box.rect.y}px"
      style:width="{box.rect.width}px"
      style:height="{box.rect.height}px"
    >
      {#if box.focused && box.notPrivate}
        <NotPrivate {app} id={box.tab.id} url={box.notPrivate} />
      {:else if box.focused && box.blank}
        <StartPage {app} {transport} />
      {:else if box.focused && box.waiting}
        <div class="failure">
          <!-- Made empty, its words a frame later, so a screen reader says them. -->
          <div class="said" role="status">
            <h2><LiveText text={copy.signInsWaitingTitle} /></h2>
            <p><LiveText text={copy.signInsWaiting} /></p>
          </div>
          <button type="button" class="action" onclick={() => void app.useMainSignIns(box.tab.id)}>
            {copy.useMainSignIns}
          </button>
        </div>
      {:else if box.focused && box.held}
        <div class="failure">
          <div class="said" role="status">
            <p><LiveText text={copy.blockerPreparing} /></p>
          </div>
        </div>
      {:else if box.focused}
        <div class="failure" role="alert">
          <h2>{copy.loadFailed}</h2>
          <p>{box.failure}</p>
          <p class="failed-host">{hostOf(box.tab.url)}</p>
          <button type="button" class="action" onclick={() => void app.reloadOrStop()}>
            {copy.retry}
          </button>
        </div>
      {:else}
        <div class="idle">
          <h2>
            {box.notPrivate
              ? copy.notPrivateTitle
              : box.blank
                ? copy.newTabPane
                : box.waiting
                  ? copy.signInsWaitingTitle
                  : box.held
                    ? box.name
                    : copy.loadFailed}
          </h2>
          {#if box.notPrivate}
            <p class="failed-host">{hostOf(box.notPrivate)}</p>
          {:else if box.waiting}
            <p>{copy.signInsWaiting}</p>
          {:else if box.held}
            <p>{copy.blockerPreparing}</p>
          {:else if box.failure}
            <p>{box.failure}</p>
            <p class="failed-host">{hostOf(box.tab.url)}</p>
          {/if}
          <button
            type="button"
            class="action"
            aria-label={copy.focusPaneNamed(box.name)}
            onclick={() => enter(box.tab.id)}
          >
            {copy.focusPane}
          </button>
        </div>
      {/if}
    </section>
  {/each}
</div>

<style>
  .panes {
    position: absolute;
    inset: 0;
    overflow: hidden;
    pointer-events: none;
  }

  .pane {
    position: absolute;
    box-sizing: border-box;
    overflow: hidden;
    pointer-events: auto;
    background: var(--color-page);
  }

  .pane:focus {
    outline: none;
  }

  .pane:focus-visible {
    outline: 3px solid var(--color-ring);
    outline-offset: -3px;
  }

  .failure,
  .idle {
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

  .said {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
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

  .failed-host {
    overflow-wrap: anywhere;
    font-size: 0.875rem;
  }

  .action {
    min-width: 44px;
    min-height: 44px;
    margin-top: 8px;
    padding: 0 22px;
    border: 0;
    border-radius: var(--radius-control);
    background: var(--color-lit);
    color: var(--color-on-lit);
    font-size: 1rem;
    font-weight: 600;
  }
</style>
