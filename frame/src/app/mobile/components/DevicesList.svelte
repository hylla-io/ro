<script lang="ts">
  import {
    ArrowDown01Icon,
    ArrowRight01Icon,
    LaptopIcon,
    SmartPhone01Icon,
    TabletIcon,
  } from "@hugeicons/core-free-icons";
  import Icon from "$shared/ui/Icon";
  import { onMount } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import type { MobileController } from "../controller.svelte";
  import { copy } from "../copy";
  import { hostOf, relativeTime, titleOf } from "../model/format";
  import { arrowMove } from "../model/keyboard";
  import { spokenName } from "../model/names";
  import { FIRST_REMOTE_TABS, isStale, remoteTabsBySpace, seenAt } from "../model/spaces";
  import TabMark from "./TabMark.svelte";

  let { app }: { app: MobileController } = $props();

  const uid = $props.id();
  const devices = $derived(app.library.devices);
  const tooOld = $derived(app.library.sync.macSupported === false);
  let root: HTMLElement | undefined = $state();
  /** A device's spaces whose every tab is listed, not only the first few. */
  const whole = new SvelteSet<string>();
  const groupKey = (device: string, space: string | null) => `${device}\u0000${space ?? ""}`;
  /** The time "seen" and out of date are told by, moved on while the list shows. */
  let now = $state(Math.floor(Date.now() / 1000));

  onMount(() => {
    const tick = setInterval(() => (now = Math.floor(Date.now() / 1000)), 30_000);
    return () => clearInterval(tick);
  });

  // While the list shows, native fetches the other devices' tabs now and
  // every 15 seconds; never before this device is linked.
  $effect(() => {
    if (app.paired) return app.watchDevices();
  });

  const COMPUTERS = new Set(["mac", "windows", "linux"]);
  const kindIcon = (kind: string) =>
    COMPUTERS.has(kind.toLowerCase())
      ? LaptopIcon
      : kind === "iPad"
        ? TabletIcon
        : SmartPhone01Icon;
  /** The Mac this device is linked to keeps the rooms. */
  const keeper = $derived(app.state.sync.macName);
  const said = (name: string) => spokenName(name, app.state.sync.household, devices);

  /** "Seen 2 min ago", or "Last synced 1 hr ago" once a device is out of date. */
  function seen(at: number | null, stale: boolean): string {
    if (at === null) return "";
    const when = relativeTime(at, now);
    return stale ? copy.lastSynced(when) : copy.seen(when);
  }

  /** Up and Down, Home and End walk the devices and their tabs. */
  function keydown(event: KeyboardEvent) {
    const buttons = [...(root?.querySelectorAll<HTMLElement>("button") ?? [])];
    const index = buttons.indexOf(event.target as HTMLElement);
    if (index < 0) return;
    const to = arrowMove(event.key, index, buttons.length);
    if (to === null) return;
    event.preventDefault();
    buttons[to]?.focus();
  }
</script>

<div class="devices" bind:this={root}>
  {#if !app.paired}
    <div class="explain">
      <p>{copy.linkFirst}</p>
      <button type="button" class="link" onclick={() => app.open("settings")}>
        {copy.linkInSettings}
      </button>
    </div>
  {:else if tooOld}
    <p class="explain">{copy.macTooOld}</p>
  {:else if devices.length === 0}
    <p class="explain">{copy.noDevicesYet}</p>
  {:else}
    {#if keeper}<p class="explain">{copy.keepsRooms(said(keeper))}</p>{/if}
    <ul class="list">
      {#each devices as device, index (device.id)}
        {const groups = $derived(
          remoteTabsBySpace(device, app.library, app.library.currentSpaceId),
        )}
        {const name = $derived(said(device.name))}
        {const open = $derived(!app.folded[device.id])}
        {const at = $derived(seenAt(device, app.library))}
        {const stale = $derived(isStale(at, now))}
        {const when = $derived(copy.deviceLine(device.kind, seen(at, stale) || copy.notSynced))}
        <li data-stale={stale}>
          <h3>
            <button
              type="button"
              class="device"
              aria-expanded={open}
              aria-controls={`${uid}-${index}`}
              onclick={() => app.toggleDevice(device.id)}
              onkeydown={keydown}
            >
              <Icon icon={kindIcon(device.kind)} size={18} />
              <span class="name">{name}</span>
              <span class="seen">{when}</span>
              <Icon icon={open ? ArrowDown01Icon : ArrowRight01Icon} size={14} />
            </button>
          </h3>
          {#if open}
            <div id={`${uid}-${index}`} class="groups">
              {#each groups as group (group.id ?? "")}
                {const key = $derived(groupKey(device.id, group.id))}
                {const all = $derived(whole.has(key))}
                {const rows = $derived(all ? group.tabs : group.tabs.slice(0, FIRST_REMOTE_TABS))}
                <h4>{group.name}</h4>
                <ul class="tabs" aria-label={copy.spaceOnDevice(group.name, name)}>
                  {#each rows as tab, row (`${row}:${tab.url}`)}
                    {const title = $derived(titleOf(tab, copy.untitled))}
                    <li>
                      <button
                        type="button"
                        class="remote"
                        data-front={tab.active}
                        aria-label={copy.openOnDevice(title, name)}
                        onclick={() => void app.openRemote(tab.url, tab.title)}
                        onkeydown={keydown}
                      >
                        <TabMark item={tab} />
                        <span class="text">
                          <span class="title">{title}</span>
                          <span class="host">{hostOf(tab.url)}</span>
                        </span>
                      </button>
                    </li>
                  {/each}
                  {#if group.tabs.length > FIRST_REMOTE_TABS}
                    <li>
                      <button
                        type="button"
                        class="more"
                        aria-expanded={all}
                        aria-label={all
                          ? copy.showFewerIn(group.name, name)
                          : copy.showAllIn(group.tabs.length, group.name, name)}
                        onclick={() => (all ? whole.delete(key) : whole.add(key))}
                        onkeydown={keydown}
                      >
                        {all ? copy.showFewer : copy.showAll(group.tabs.length)}
                      </button>
                    </li>
                  {/if}
                </ul>
              {:else}
                <p class="none">{copy.noTabsOpen}</p>
              {/each}
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .devices {
    display: grid;
    gap: 4px;
  }

  .explain {
    margin: 0;
    padding: 4px 8px 8px;
    color: var(--color-muted);
    font-size: 0.875rem;
    line-height: 1.45;
  }

  .explain p {
    margin: 0 0 8px;
  }

  .link {
    min-height: 44px;
    padding: 0 14px;
    border: 0;
    border-radius: var(--radius-control);
    background: var(--color-control);
    color: var(--color-on-control);
    font-weight: 600;
    box-shadow: var(--shadow-control);
  }

  .list,
  .tabs {
    display: grid;
    gap: 2px;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  h3 {
    margin: 0;
    font-size: inherit;
    font-weight: inherit;
  }

  h4 {
    margin: 6px 8px 2px 16px;
    color: var(--color-muted);
    font-size: 0.75rem;
    font-weight: 600;
  }

  .device {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    min-height: 44px;
    padding: 0 8px;
    border: 0;
    border-radius: var(--radius-row);
    background: transparent;
    color: var(--color-text);
    font-weight: 600;
    text-align: start;
  }

  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .seen {
    flex: none;
    color: var(--color-muted);
    font-size: 0.75rem;
    font-weight: 450;
  }

  .remote {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    min-height: 44px;
    padding: 4px 8px 4px 16px;
    border: 0;
    border-radius: var(--radius-row);
    background: transparent;
    color: var(--color-label-secondary);
    text-align: start;
  }

  .more {
    width: 100%;
    min-height: 44px;
    padding: 0 8px 0 16px;
    border: 0;
    border-radius: var(--radius-row);
    background: transparent;
    color: var(--color-text);
    font-weight: 550;
    text-align: start;
  }

  .device:active,
  .remote:active,
  .more:active {
    background: var(--row-pressed);
  }

  .text {
    display: grid;
    flex: 1;
    min-width: 0;
  }

  .title,
  .host {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .host {
    color: var(--color-muted);
    font-size: 0.75rem;
  }

  .remote[data-front="true"] .title {
    color: var(--color-text);
    font-weight: 550;
  }

  /* Out of date: quieter text, never fainter than the muted colour, and the
     words say so; no opacity, which would take the contrast below the floor. */
  li[data-stale="true"] .name {
    color: var(--color-muted);
    font-weight: 500;
  }

  li[data-stale="true"] .remote,
  li[data-stale="true"] .remote[data-front="true"] .title {
    color: var(--color-muted);
    font-weight: 450;
  }

  li[data-stale="true"] .remote :global(.mark) {
    filter: grayscale(1);
  }

  .none {
    margin: 0;
    padding: 8px 16px;
    color: var(--color-muted);
    font-size: 0.8125rem;
  }
</style>
