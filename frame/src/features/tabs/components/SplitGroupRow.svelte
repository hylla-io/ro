<script lang="ts">
  import * as m from "$shared/i18n/messages";
  import { Cancel01Icon } from "@hugeicons/core-free-icons";
  import type { TabView } from "$shared/ipc/bindings";
  import Icon from "$shared/ui/Icon";
  import TabRow from "./TabRow.svelte";

  let {
    tabs,
    activeId,
    selectedIds = [],
    splitting,
    closable = true,
    motionKey,
    class: className = "",
    onSelect,
    onClose,
    onExit,
    onContextMenu,
    onPointerDown,
    onPointerMove,
    onPointerUp,
    onPointerCancel,
  }: {
    tabs: TabView[];
    activeId: string | null;
    selectedIds?: readonly string[];
    splitting: boolean;
    closable?: boolean;
    motionKey?: string;
    class?: string;
    onSelect: (id: string, event: MouseEvent) => void;
    onClose: (id: string) => void;
    /** Ends the split; both tabs stay open. */
    onExit: (event: MouseEvent) => void;
    onContextMenu: (event: MouseEvent, tab: TabView) => void;
    onPointerDown: (event: PointerEvent, tab: TabView) => void;
    onPointerMove: (event: PointerEvent) => void;
    onPointerUp: (event: PointerEvent) => void;
    onPointerCancel: (event: PointerEvent) => void;
  } = $props();

  let holdsActive = $derived(tabs.some((tab) => tab.id === activeId));
  const uid = $props.id();
</script>

<!--
  One split group reads as a single object: the members share an enclosure and
  a hairline seam. A quiet head names it and holds the one way out, always
  shown, so leaving a split never depends on knowing a gesture.
-->
<li
  data-motion-key={motionKey}
  class={[
    "overflow-hidden rounded-row transition-[box-shadow] duration-[var(--motion-fast)]",
    className,
  ]}
  class:bg-fill={!holdsActive}
  class:shadow-raised={holdsActive}
>
  <div class="split-head">
    <span id={`${uid}-title`} class="split-title">{m.split_group_title()}</span>
    <button
      type="button"
      class="split-exit"
      aria-label={m.command_split_exit()}
      title={m.command_split_exit()}
      onclick={onExit}
    >
      <Icon icon={Cancel01Icon} size={12} />
    </button>
  </div>
  <ul class="grid grid-cols-2" role="list" aria-labelledby={`${uid}-title`}>
    {#each tabs as tab, index (tab.id)}
      <TabRow
        {tab}
        grouped
        {closable}
        class={index > 0 ? "border-s border-border" : ""}
        active={tab.id === activeId}
        selected={selectedIds.includes(tab.id)}
        multiSelecting={selectedIds.length >= 2}
        splitCandidate={splitting && tab.id !== activeId}
        {onSelect}
        {onClose}
        {onContextMenu}
        {onPointerDown}
        {onPointerMove}
        {onPointerUp}
        {onPointerCancel}
      />
    {/each}
  </ul>
</li>

<style>
  .split-head {
    display: flex;
    align-items: center;
    gap: 4px;
    padding-inline: 10px 2px;
    color: var(--color-label-secondary);
    font-size: 11px;
    font-weight: 500;
  }

  .split-title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  /* Always shown, at the 24px target the rest of the column keeps. */
  .split-exit {
    display: flex;
    flex: none;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    border: 0;
    border-radius: var(--radius-inset);
    background: transparent;
    color: var(--color-label-secondary);
    cursor: default;
    transition:
      background-color var(--motion-fast) var(--ease-out),
      color var(--motion-fast) var(--ease-out);
  }

  .split-exit:hover {
    background: var(--row-pressed);
    color: var(--color-text);
  }

  .split-exit:focus-visible {
    outline-offset: -2px;
  }
</style>
