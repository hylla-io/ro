<script lang="ts">
  import { LaptopIcon, SmartPhone01Icon, TabletIcon } from "@hugeicons/core-free-icons";
  import Icon from "$shared/ui/Icon";
  import { copy } from "../copy";
  import type { HouseholdDevice } from "../ipc";
  import { relativeTime } from "../model/format";

  // Every device of the household, from the record the Mac shares: what
  // each is and how it stands, in words. Nothing here is a control.
  let { devices }: { devices: readonly HouseholdDevice[] } = $props();

  const now = Math.floor(Date.now() / 1000);

  const icon = (kind: string | null | undefined) => {
    const word = (kind ?? "").toLowerCase();
    if (word === "ipad") return TabletIcon;
    if (word === "iphone") return SmartPhone01Icon;
    return LaptopIcon;
  };

  function standing(device: HouseholdDevice): string {
    if (device.thisDevice) return copy.householdThis;
    if (device.keepsRooms) return copy.householdKeepsRooms;
    if (device.lastSeen) return copy.seen(relativeTime(device.lastSeen, now));
    return copy.householdNotHeard;
  }
</script>

<ul class="household" aria-label={copy.householdList}>
  {#each devices as device (device.id)}
    {@const kind = copy.kindName(device.kind)}
    <li>
      <Icon icon={icon(device.kind)} size={18} />
      <span class="text">
        <span class="name">{device.name ?? kind}</span>
        <span class="line">{copy.deviceLine(kind, standing(device))}</span>
        {#if device.knownThrough}
          <span class="line">{copy.knownThrough(device.knownThrough)}</span>
        {/if}
      </span>
    </li>
  {/each}
</ul>
<p class="elsewhere">{copy.householdRemoveElsewhere}</p>

<style>
  .household {
    display: grid;
    gap: 2px;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 44px;
    padding: 4px 8px;
    color: var(--color-text);
  }

  .text {
    display: grid;
    flex: 1;
    min-width: 0;
  }

  .name {
    overflow: hidden;
    font-weight: 600;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .elsewhere {
    margin: 6px 8px 0;
    color: var(--color-muted);
    font-size: 0.75rem;
  }

  .line {
    color: var(--color-muted);
    font-size: 0.75rem;
  }
</style>
