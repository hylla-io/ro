<script module lang="ts">
  import type * as Devices from "$domain/devices";
  import type { SyncDeviceTabs } from "$shared/ipc/bindings";

  /** What the list reads of the devices module, handed in by the button
   *  that is always loaded. This list loads on demand, and any import of the
   *  module from here makes the bundler split the window's first load into
   *  more requests than the native protocol allows (bootstrap-report.ts). */
  export type DevicesKit = {
    /** The other devices, kept current by the button's watch. */
    list: readonly SyncDeviceTabs[];
    copy: typeof Devices.devicesCopy;
    FIRST_ROWS: typeof Devices.FIRST_ROWS;
    groupBySpace: typeof Devices.groupBySpace;
    hostOf: typeof Devices.hostOf;
    isLive: typeof Devices.isLive;
    deviceShape: typeof Devices.deviceShape;
    seenAgo: typeof Devices.seenAgo;
  };

  /** One group of a device's tabs, as `groupBySpace` gives it. */
  type TabGroup = ReturnType<typeof Devices.groupBySpace>[number];
</script>

<script lang="ts">
  import {
    ArrowRight01Icon,
    LaptopIcon,
    SmartPhone01Icon,
    TabletIcon,
  } from "@hugeicons/core-free-icons";
  import { tabs } from "$domain/tabs";
  import { commands, type SyncDeviceTab } from "$shared/ipc/bindings";
  import { deviceName } from "$shared/lib/shown-name";
  import Icon from "$shared/ui/Icon";
  import { SvelteSet } from "svelte/reactivity";

  let {
    kit,
    onopen,
  }: {
    kit: DevicesKit;
    /** Told once a tab is opened here, so the panel holding the list can go. */
    onopen?: () => void;
  } = $props();
  const { list, copy, FIRST_ROWS, groupBySpace, hostOf, isLive, deviceShape, seenAgo } =
    $derived(kit);

  const uid = $props.id();
  // Devices start open; the owner's choice holds while the window runs.
  const collapsed = new SvelteSet<string>();
  // Groups showing every tab, by device and group.
  const expanded = new SvelteSet<string>();

  const spaces = $derived(tabs.spaces().map(({ id, name }) => ({ id, name })));
  const shapes = { laptop: LaptopIcon, tablet: TabletIcon, phone: SmartPhone01Icon };
  const now = $derived.by(() => {
    void list;
    return Math.floor(Date.now() / 1000);
  });

  function toggle(set: SvelteSet<string>, id: string) {
    if (!set.delete(id)) set.add(id);
  }

  function meta(device: SyncDeviceTabs, live: boolean) {
    if (device.last_seen === null) return copy.notSeen(device.kind);
    const when = seenAgo(device.last_seen, now);
    return live ? copy.seen(device.kind, when) : copy.lastSeen(device.kind, when);
  }

  /** What a group is called: its space, "Other", or nothing when a device
   *  names no space and its one group needs no heading. */
  function nameOf(group: TabGroup): string | null {
    if (group.kind === "space") return group.name;
    return group.kind === "other" ? copy.otherSpace : null;
  }

  const keyOf = (group: TabGroup) => (group.kind === "space" ? `s:${group.id}` : group.kind);

  function listLabel(group: TabGroup, device: string) {
    if (group.kind === "space") return copy.tabsIn(device, group.name);
    return group.kind === "other" ? copy.otherTabsOf(device) : copy.tabsOf(device);
  }

  /** What each device row draws: worked out here, once, so the markup only
   *  reads plain values. */
  const cards = $derived(
    list.map((device, at) => {
      const live = isLive(device.last_seen, now);
      const name = deviceName(device.name, device.kind);
      const body = `${uid}-device-${at}`;
      const groups = groupBySpace(device.tabs, tabs.activeSpaceId(), spaces).map((group, g) => {
        const heading = nameOf(group);
        const key = `${device.id}\u0000${keyOf(group)}`;
        const all = expanded.has(key);
        const count = group.tabs.length;
        return {
          key,
          name: heading,
          all,
          listId: `${body}-group-${g}`,
          label: listLabel(group, name),
          rows: all ? group.tabs : group.tabs.slice(0, FIRST_ROWS),
          more: count > FIRST_ROWS,
          toggleText: all ? copy.showFewer : copy.showAll(count),
          toggleLabel:
            heading === null
              ? undefined
              : all
                ? copy.showFewerIn(heading)
                : copy.showAllIn(count, heading),
        };
      });
      return {
        device,
        name,
        live,
        body,
        meta: meta(device, live),
        open: !collapsed.has(device.id),
        groups,
      };
    }),
  );

  function open(tab: SyncDeviceTab) {
    void commands.browserOpenUrl(tab.url, true).catch(() => undefined);
    onopen?.();
  }
</script>

<!-- The other devices and what each has open, grouped by the space each tab
     is in, as the devices panel lists them. Who may see them, and keeping the
     list current, is the panel's business. -->
<div class="devices">
  {#each cards as card (card.device.id)}
    <div class="device" data-live={card.live}>
      <h3 class="device-title">
        <button
          type="button"
          class="device-head"
          aria-expanded={card.open}
          aria-controls={card.body}
          onclick={() => toggle(collapsed, card.device.id)}
        >
          <span class="chevron" data-open={card.open} aria-hidden="true">
            <Icon icon={ArrowRight01Icon} size={12} />
          </span>
          <span class="glyph" aria-hidden="true">
            <Icon icon={shapes[deviceShape(card.device.kind)]} size={15} />
          </span>
          <span class="device-text">
            <span class="device-name">{card.name}</span>
            <span class="device-meta">{card.meta}</span>
          </span>
        </button>
      </h3>
      <div id={card.body} hidden={!card.open}>
        {#if card.open}
          {#each card.groups as group (group.key)}
            <div class="space-group">
              {#if group.name !== null}
                <h4 class="space-name">{group.name}</h4>
              {/if}
              <ul id={group.listId} class="device-tabs" aria-label={group.label}>
                {#each group.rows as tab, row (`${row}:${tab.url}`)}
                  <li>
                    <button
                      type="button"
                      class="device-tab"
                      title={tab.url}
                      aria-label={copy.open(tab.title || hostOf(tab.url), card.name)}
                      onclick={() => open(tab)}
                    >
                      <span class="tab-title">{tab.title || hostOf(tab.url)}</span>
                      <span class="tab-host">
                        {hostOf(tab.url)}{#if tab.active}<span class="front">
                            · {copy.inFront}
                          </span>{/if}
                      </span>
                    </button>
                  </li>
                {/each}
              </ul>
              {#if group.more}
                <button
                  type="button"
                  class="show-all"
                  aria-expanded={group.all}
                  aria-controls={group.listId}
                  aria-label={group.toggleLabel}
                  onclick={() => toggle(expanded, group.key)}
                >
                  {group.toggleText}
                </button>
              {/if}
            </div>
          {:else}
            <p class="device-empty">{copy.noTabs}</p>
          {/each}
        {/if}
      </div>
    </div>
  {/each}
</div>

<style>
  .devices {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  /* The accordion's heading only names the button inside it. */
  .device-title {
    margin: 0;
    font: inherit;
  }

  .space-name {
    margin: 0;
    padding: 6px 8px 2px 28px;
    color: var(--color-muted);
    font-size: var(--text-label);
    font-weight: 500;
  }

  .device-head,
  .device-tab,
  .show-all {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    min-inline-size: 0;
    min-height: var(--row-sidebar);
    padding-inline: 8px;
    border: 0;
    border-radius: var(--radius-row);
    background: transparent;
    color: var(--color-text);
    font: inherit;
    font-size: var(--sidebar-row-text);
    text-align: start;
    cursor: default;
    transition: background-color var(--motion-fast) var(--ease-out);
  }

  .chevron {
    display: grid;
    flex: none;
    color: var(--color-muted);
    place-items: center;
    transition: transform var(--motion-fast) var(--ease-out);
  }

  .chevron[data-open="true"] {
    transform: rotate(90deg);
  }

  .glyph {
    display: grid;
    flex: none;
    color: var(--color-label-secondary);
    place-items: center;
  }

  .device-text,
  .device-tab {
    flex-direction: column;
    align-items: flex-start;
    gap: 0;
  }

  .device-text {
    display: flex;
    flex: 1;
    min-inline-size: 0;
  }

  .device-name,
  .device-meta,
  .tab-title,
  .tab-host {
    max-inline-size: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .device-meta,
  .tab-host,
  .device-empty {
    color: var(--color-muted);
    font-size: var(--text-label);
  }

  .device-tabs {
    display: flex;
    flex-direction: column;
    gap: 1px;
    margin: 0;
    padding: 0 0 0 20px;
    list-style: none;
  }

  .device-tab {
    justify-content: center;
    padding-block: 3px;
  }

  .show-all {
    margin-inline-start: 20px;
    width: calc(100% - 20px);
    color: var(--color-muted);
  }

  .device-empty {
    margin: 0;
    padding: 4px 8px 6px 28px;
  }

  .device-head:hover,
  .device-tab:hover,
  .show-all:hover {
    background: var(--row-hover);
  }

  .device-head:focus-visible,
  .device-tab:focus-visible,
  .show-all:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: -2px;
    background: var(--row-hover);
  }

  /* A device not heard from for a while steps back, still readable: its
     line says "last synced" in words as well. */
  .device[data-live="false"] .device-name,
  .device[data-live="false"] .tab-title,
  .device[data-live="false"] .glyph {
    color: var(--color-muted);
  }

  @media (prefers-reduced-motion: reduce) {
    .device-head,
    .device-tab,
    .show-all,
    .chevron {
      transition: none;
    }
  }
</style>
