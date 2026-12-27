<script lang="ts">
  import { LaptopIcon, SmartPhone01Icon, TabletIcon } from "@hugeicons/core-free-icons";
  import Button from "$shared/ui/Button";
  import Icon from "$shared/ui/Icon";
  import { tick } from "svelte";
  import { copy } from "../copy";
  import type { HouseholdDevice } from "../ipc";
  import { relativeTime } from "../model/format";
  import { spokenName } from "../model/names";

  // Every device of the group, from the record the Mac shares: what each is
  // and how it stands, in words. This device's own row can leave the group;
  // every other device is removed on the first computer.
  let {
    devices,
    signIns = false,
    onleave,
  }: {
    devices: readonly HouseholdDevice[];
    /** Sign-ins here wait for the Mac: leaving removes them, so the question says so. */
    signIns?: boolean;
    onleave: () => void;
  } = $props();

  const uid = $props.id();
  const now = Math.floor(Date.now() / 1000);
  let confirming = $state(false);
  let leaveButton = $state<HTMLButtonElement>();
  let confirmButton = $state<HTMLButtonElement>();
  const firstName = $derived(devices.find((device) => device.first)?.name ?? null);

  const icon = (kind: string | null | undefined) => {
    const word = (kind ?? "").toLowerCase();
    if (word === "ipad") return TabletIcon;
    if (word === "iphone") return SmartPhone01Icon;
    return LaptopIcon;
  };

  /** Its name, or its claim when it gave the name itself; its kind without one. */
  function title(device: HouseholdDevice, kind: string): string {
    if (!device.name) return kind;
    return device.callsItself ? copy.householdCallsItself(device.name) : device.name;
  }

  function standing(device: HouseholdDevice): string {
    if (device.thisDevice) return copy.householdThis;
    if (device.keepsRooms) return copy.householdKeepsRooms;
    if (device.lastSeen) return copy.seen(relativeTime(device.lastSeen, now));
    return copy.householdNotHeard;
  }

  async function ask() {
    confirming = true;
    await tick();
    confirmButton?.focus();
  }

  async function cancel() {
    confirming = false;
    await tick();
    leaveButton?.focus();
  }
</script>

<ul class="household" aria-label={copy.householdList}>
  {#each devices as device (device.id)}
    {const kind = $derived(copy.kindName(device.kind))}
    <li>
      <div class="device">
        <Icon icon={icon(device.kind)} size={18} />
        <span class="text">
          <span class="name">{title(device, kind)}</span>
          <span class="line">
            {copy.deviceLine(
              device.first ? `${kind} · ${copy.householdFirst}` : kind,
              standing(device),
            )}
          </span>
          {#if device.knownThrough}
            <span class="line">{copy.knownThrough(spokenName(device.knownThrough, devices))}</span>
          {/if}
          {#if !device.thisDevice && !device.first}
            <span class="line">
              {copy.removeOnFirst(firstName && spokenName(firstName, devices))}
            </span>
          {/if}
        </span>
        {#if device.thisDevice && !confirming}
          <Button
            variant="ghost"
            aria-label={copy.leaveLabel}
            bind:ref={leaveButton}
            onclick={() => void ask()}
          >
            {copy.leave}
          </Button>
        {/if}
      </div>
      {#if device.thisDevice && confirming}
        <div class="confirm">
          <span id={`${uid}-leave`}>{signIns ? copy.leaveConfirmSignIns : copy.leaveConfirm}</span>
          <div class="buttons">
            <Button
              variant="danger"
              aria-label={copy.leaveLabel}
              aria-describedby={`${uid}-leave`}
              bind:ref={confirmButton}
              onclick={() => {
                confirming = false;
                onleave();
              }}
            >
              {copy.leave}
            </Button>
            <Button variant="ghost" onclick={() => void cancel()}>{copy.cancel}</Button>
          </div>
        </div>
      {/if}
    </li>
  {/each}
</ul>

<style>
  .household {
    display: grid;
    gap: 2px;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: grid;
    gap: 6px;
    padding: 4px 8px;
    color: var(--color-text);
  }

  .device {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 44px;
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

  .line {
    color: var(--color-muted);
    font-size: 0.75rem;
  }

  .confirm {
    display: grid;
    gap: 8px;
    font-size: 0.875rem;
  }

  .buttons {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
</style>
