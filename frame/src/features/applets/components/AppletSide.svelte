<script lang="ts">
  import type { AppletPaneView, AppletRect, AppletStageView } from "$shared/ipc/bindings";
  import * as stage from "../lib/stage.svelte";
  import { appletCopy } from "../lib/copy";
  import AppletDivider from "./AppletDivider.svelte";

  /*
   * Applets beside the pages: over each one's pane a bar with its name and
   * the stage controls, and its divider in the gap between it and the rest.
   * Native lays every part out and says where they stand, in the layout's
   * focus order; the chrome fills the window under them, so each bar and
   * divider is an ordinary chrome control, reached by Tab in that order,
   * with names VoiceOver reads.
   */

  let { view }: { view: AppletStageView } = $props();

  const px = (value: number | null) => `${value ?? 0}px`;
  const right = (rect: AppletRect) => (rect.x ?? 0) + (rect.width ?? 0);
  const bottom = (rect: AppletRect) => (rect.y ?? 0) + (rect.height ?? 0);

  /** Every pane, its divider and the pages: the content region they share. */
  function region(): { left: number; right: number; bottom: number } {
    const rects: AppletRect[] = view.panes.flatMap((pane) => [
      pane.bar,
      pane.view,
      ...(pane.divider ? [pane.divider] : []),
    ]);
    if (view.pages) rects.push(view.pages);
    return {
      left: Math.min(...rects.map((rect) => rect.x ?? 0)),
      right: Math.max(...rects.map(right)),
      bottom: Math.max(...rects.map(bottom)),
    };
  }

  /*
   * How far the chrome's page area keeps clear of the panes at each edge.
   * With no page area one applet takes the whole region.
   */
  const room = $derived.by(() => {
    const all = region();
    const pages = view.pages;
    if (pages) {
      return {
        left: (pages.x ?? 0) - all.left,
        right: all.right - right(pages),
        bottom: all.bottom - bottom(pages),
      };
    }
    const only = view.panes[0];
    const width = all.right - all.left;
    return {
      left: only?.edge === "left" ? width : 0,
      right: only?.edge === "right" ? width : 0,
      bottom: only?.edge === "bottom" ? all.bottom - (only.bar.y ?? 0) : 0,
    };
  });

  $effect(() => {
    const root = document.documentElement;
    root.dataset["appletPanes"] = String(view.panes.length);
    root.style.setProperty("--applet-room-left", `${room.left}px`);
    root.style.setProperty("--applet-room-right", `${room.right}px`);
    root.style.setProperty("--applet-room-bottom", `${room.bottom}px`);
    return () => {
      delete root.dataset["appletPanes"];
      for (const edge of ["left", "right", "bottom"]) {
        root.style.removeProperty(`--applet-room-${edge}`);
      }
    };
  });

  /** The next bar's first control, for the keyboard once a pane closes. */
  function focusAfterClose(name: string): void {
    const rest = view.panes.filter((pane) => pane.name !== name);
    void stage.close(name).then(() => {
      const next = rest[0];
      if (!next) return;
      const control = document.querySelector<HTMLElement>(
        `[data-applet-bar="${CSS.escape(next.name)}"] button`,
      );
      control?.focus();
    });
  }

  /** The next edge the pane fits at, or null: then Move is not offered. */
  const moveTo = (pane: AppletPaneView) => stage.nextEdge(pane.edge, pane.moves);
</script>

{#each view.panes as pane (pane.name)}
  {const to = $derived(moveTo(pane))}
  <section
    class="applet-side-bar"
    data-applet-bar={pane.name}
    aria-label={appletCopy.sideBar(pane.name)}
    style:left={px(pane.bar.x)}
    style:top={px(pane.bar.y)}
    style:width={px(pane.bar.width)}
    style:height={px(pane.bar.height)}
  >
    <h2 class="applet-side-name" title={appletCopy.switchHint(pane.name)}>{pane.name}</h2>
    <button
      type="button"
      class="applet-side-control"
      aria-label={appletCopy.wholeLabel(pane.name)}
      onclick={() => void stage.showWhole(pane.name)}
    >
      {appletCopy.whole}
    </button>
    {#if to}
      <button
        type="button"
        class="applet-side-control"
        aria-label={appletCopy.moveLabel(pane.name, to)}
        onclick={() => void stage.showBeside(pane.name, to)}
      >
        {appletCopy.moveText(to)}
      </button>
    {/if}
    <button
      type="button"
      class="applet-side-control"
      aria-label={appletCopy.closeLabel(pane.name)}
      aria-keyshortcuts={view.panes.length === 1 ? "Meta+Alt+B" : undefined}
      onclick={() => focusAfterClose(pane.name)}
    >
      {appletCopy.close}
    </button>
  </section>
  <!-- A window too small for every pane gives one applet the whole region:
       no divider, and the bar keeps the way out. -->
  {#if pane.divider}
    <AppletDivider
      {pane}
      divider={pane.divider}
      onmove={(x, y) => stage.moveDivider(pane.name, x, y)}
    />
  {/if}
{/each}

<style>
  .applet-side-bar {
    position: fixed;
    z-index: 30;
    display: flex;
    align-items: center;
    gap: 4px;
    box-sizing: border-box;
    padding-inline: 12px 4px;
    border-block-end: 1px solid var(--color-border);
    border-start-start-radius: var(--radius-row);
    border-start-end-radius: var(--radius-row);
    background: var(--color-chrome);
    color: var(--color-text);
  }

  .applet-side-name {
    flex: 1;
    min-inline-size: 0;
    margin: 0;
    overflow: hidden;
    font-size: 13px;
    font-weight: 600;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .applet-side-control {
    flex: none;
    min-block-size: 44px;
    min-inline-size: 44px;
    padding-inline: 10px;
    border: 0;
    border-radius: var(--radius-row);
    background: transparent;
    color: var(--color-label-secondary);
    font: inherit;
    font-size: 13px;
    cursor: default;
  }

  .applet-side-control:hover,
  .applet-side-control:focus-visible {
    background: var(--row-hover);
    color: var(--color-text);
  }

  .applet-side-control:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: -2px;
  }

  /* Fork: the chrome's page area (the browser shell's stage column) keeps
     clear of the applet panes, so the New Tab page and a page that could
     not show stand beside the applets, not under them. */
  :global(html[data-applet-panes] .stage-column) {
    padding-inline: var(--applet-room-left, 0) var(--applet-room-right, 0);
    padding-block-end: var(--applet-room-bottom, 0);
  }

  @media (forced-colors: active) {
    .applet-side-control {
      border: 1px solid ButtonText;
    }
  }
</style>
