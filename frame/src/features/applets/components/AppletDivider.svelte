<script lang="ts">
  import { onMount } from "svelte";
  import type { AppletPaneView, AppletRect } from "$shared/ipc/bindings";
  import { appletCopy } from "../lib/copy";

  /*
   * The divider between an applet's pane and the rest (the pages, and the
   * applets nearer them): a fork copy of the split feature's Dividers
   * behaviour (pointer capture, one move per animation frame, keyboard
   * steps of 12 and 36 points), drawn in the gap native leaves for it. That
   * gap is wider than the pages' own, so the whole target is chrome no
   * native view covers. Native holds the share within bounds and says where
   * the divider then stands.
   */

  let {
    pane,
    divider,
    onmove,
  }: {
    pane: AppletPaneView;
    divider: AppletRect;
    onmove: (x: number, y: number) => Promise<void>;
  } = $props();

  const KEYBOARD_STEP = 12;
  const KEYBOARD_LARGE_STEP = 36;

  let animationFrame = 0;
  let activePointer: number | null = null;
  let captureTarget: HTMLElement | null = null;
  let previousCursor = "";
  let keyboardBusy = false;
  let pendingAt: { x: number; y: number } | null = null;

  const coordinate = (value: number | null): number => value ?? 0;
  /** A pane at the bottom has a divider across, moved up and down. */
  const across = $derived(pane.edge === "bottom");
  /*
   * The share of the part before the divider (left or top) in percent: the
   * applet's at the left edge, the rest's otherwise. It is the share the
   * pane shows, not the one kept: in a tight window each part's least size
   * can hold the pane larger than the kept share.
   */
  const applet = $derived(Math.round(Math.min(100, Math.max(0, (pane.share ?? 0.5) * 100))));
  const position = $derived(pane.edge === "left" ? applet : 100 - applet);

  function middle(): { x: number; y: number } {
    return {
      x: coordinate(divider.x) + coordinate(divider.width) / 2,
      y: coordinate(divider.y) + coordinate(divider.height) / 2,
    };
  }

  function restorePointerState(): void {
    const target = captureTarget;
    const pointer = activePointer;
    activePointer = null;
    captureTarget = null;
    // Releasing capture can deliver lostpointercapture synchronously.
    if (target && pointer != null && target.hasPointerCapture(pointer)) {
      target.releasePointerCapture(pointer);
    }
    document.body.style.cursor = previousCursor;
  }

  function handleMove(event: PointerEvent): void {
    if (event.pointerId !== activePointer) return;
    pendingAt = { x: event.clientX, y: event.clientY };
    if (animationFrame !== 0) return;
    animationFrame = requestAnimationFrame(() => {
      animationFrame = 0;
      const at = pendingAt;
      pendingAt = null;
      if (at !== null) void onmove(at.x, at.y);
    });
  }

  function finishPointer(at: { x: number; y: number } | null): void {
    if (activePointer == null) return;
    if (animationFrame !== 0) {
      cancelAnimationFrame(animationFrame);
      animationFrame = 0;
    }
    const last = at ?? pendingAt;
    pendingAt = null;
    if (last !== null) void onmove(last.x, last.y);
    restorePointerState();
  }

  function handleUp(event: PointerEvent): void {
    if (event.pointerId !== activePointer) return;
    finishPointer(event.type === "pointerup" ? { x: event.clientX, y: event.clientY } : null);
  }

  const handleBlur = () => finishPointer(null);

  function handleDown(event: PointerEvent): void {
    if (activePointer != null || event.button !== 0) return;
    event.preventDefault();
    activePointer = event.pointerId;
    captureTarget = event.currentTarget as HTMLElement;
    previousCursor = document.body.style.cursor;
    captureTarget.setPointerCapture(event.pointerId);
    document.body.style.cursor = across ? "row-resize" : "col-resize";
  }

  /** Which way a key moves the divider along its axis: toward the start (-1) or the end (1). */
  function direction(key: string): number {
    if (across) {
      if (key === "ArrowUp" || key === "ArrowLeft") return -1;
      if (key === "ArrowDown" || key === "ArrowRight") return 1;
      return 0;
    }
    if (key === "ArrowLeft" || key === "ArrowDown") return -1;
    if (key === "ArrowRight" || key === "ArrowUp") return 1;
    return 0;
  }

  async function handleKeydown(event: KeyboardEvent): Promise<void> {
    const way = direction(event.key);
    const here = middle();
    const along = across ? here.y : here.x;
    let target: number | null = null;
    if (way !== 0) {
      const step = event.shiftKey ? KEYBOARD_LARGE_STEP : KEYBOARD_STEP;
      target = along + way * step;
    } else if (event.key === "Home") {
      target = -1e6;
    } else if (event.key === "End") {
      target = 1e6;
    }
    if (target === null || keyboardBusy) return;
    event.preventDefault();
    keyboardBusy = true;
    try {
      // Awaiting keeps key presses in order; native holds the bounds.
      await (across ? onmove(here.x, target) : onmove(target, here.y));
    } finally {
      keyboardBusy = false;
    }
  }

  onMount(() => {
    window.addEventListener("pointermove", handleMove);
    window.addEventListener("pointerup", handleUp);
    window.addEventListener("pointercancel", handleUp);
    window.addEventListener("lostpointercapture", handleUp);
    window.addEventListener("blur", handleBlur);

    return () => {
      window.removeEventListener("pointermove", handleMove);
      window.removeEventListener("pointerup", handleUp);
      window.removeEventListener("pointercancel", handleUp);
      window.removeEventListener("lostpointercapture", handleUp);
      window.removeEventListener("blur", handleBlur);
      finishPointer(null);
    };
  });
</script>

<!-- A focusable separator is the WAI-ARIA window splitter; Svelte counts
     every separator as static. The same ignore as SidebarResizeHandle. -->
<!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
<div
  class={["applet-divider", { across }]}
  role="separator"
  tabindex="0"
  aria-label={appletCopy.divider(pane.name)}
  aria-orientation={across ? "horizontal" : "vertical"}
  aria-valuemin={0}
  aria-valuemax={100}
  aria-valuenow={position}
  aria-valuetext={appletCopy.dividerValue(pane.name, applet, pane.edge)}
  style:left={`${coordinate(divider.x)}px`}
  style:top={`${coordinate(divider.y)}px`}
  style:width={`${coordinate(divider.width)}px`}
  style:height={`${coordinate(divider.height)}px`}
  onpointerdown={handleDown}
  onkeydown={(event) => void handleKeydown(event)}
>
  <span class="applet-divider-line" aria-hidden="true"></span>
</div>

<style>
  .applet-divider {
    position: fixed;
    z-index: 40;
    touch-action: none;
    cursor: col-resize;
    outline: none;
  }

  .applet-divider-line {
    position: absolute;
    inset-block: 0;
    inset-inline-start: 50%;
    inline-size: 1px;
    background: var(--color-border);
    opacity: 0;
    transform: translateX(-50%);
    transition: opacity var(--motion-fast) var(--ease-out);
    pointer-events: none;
  }

  .applet-divider:hover .applet-divider-line {
    opacity: 0.8;
  }

  .applet-divider:focus-visible .applet-divider-line {
    inline-size: 2px;
    background: var(--color-ring);
    opacity: 1;
  }

  .applet-divider.across {
    cursor: row-resize;
  }

  .applet-divider.across .applet-divider-line {
    inset-block: auto;
    inset-block-start: 50%;
    inset-inline: 0;
    inline-size: auto;
    block-size: 1px;
    transform: translateY(-50%);
  }

  .applet-divider.across:focus-visible .applet-divider-line {
    inline-size: auto;
    block-size: 2px;
  }

  @media (forced-colors: active) {
    .applet-divider-line {
      background: CanvasText;
      opacity: 1;
    }

    .applet-divider:focus-visible .applet-divider-line {
      background: Highlight;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .applet-divider-line {
      transition: none;
    }
  }
</style>
