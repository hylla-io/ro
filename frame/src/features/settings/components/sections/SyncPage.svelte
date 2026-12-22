<script lang="ts">
  import { onMount, tick } from "svelte";
  import {
    commands,
    type SyncAddedFrom,
    type SyncAway,
    type SyncDevice,
    type SyncHadRemoved,
    type SyncLinkRequest,
    type SyncNamed,
    type SyncOther,
    type SyncRemoved,
    type SyncStatus,
  } from "$shared/ipc/bindings";
  import { devices } from "$domain/devices";
  import * as notices from "$session/notice.svelte";
  import Button from "$shared/ui/Button";
  import Icon from "$shared/ui/Icon";
  import SettingsGroup from "$shared/ui/SettingsGroup";
  import SettingsRow from "$shared/ui/SettingsRow";
  import Switch from "$shared/ui/Switch";
  import Add01Icon from "@hugeicons/core-free-icons/Add01Icon";
  import Alert02Icon from "@hugeicons/core-free-icons/Alert02Icon";
  import ComputerIcon from "@hugeicons/core-free-icons/ComputerIcon";
  import Delete02Icon from "@hugeicons/core-free-icons/Delete02Icon";
  import Link01Icon from "@hugeicons/core-free-icons/Link01Icon";
  import RefreshIcon from "@hugeicons/core-free-icons/RefreshIcon";
  import SmartPhone01Icon from "@hugeicons/core-free-icons/SmartPhone01Icon";
  import AccountDialog from "../account/AccountDialog.svelte";
  import * as m from "$shared/i18n/messages";
  import ComputerName from "../sync/ComputerName.svelte";
  import JoinDialog from "../sync/JoinDialog.svelte";
  import AgentWorkGroup from "../sync/AgentWorkGroup.svelte";
  import LinkDialog from "../sync/LinkDialog.svelte";
  import RoomsGroup from "../sync/RoomsGroup.svelte";
  import {
    AWAKE_SECONDS,
    ago,
    agoIn,
    isComputer,
    kindLabel,
    syncCopy as copy,
  } from "../../lib/sync";
  import { formatLocale } from "$shared/lib/format-locale";

  // Tailscale can change behind ro's back: read on open, when the
  // window comes back, and on Check again; never on a timer.
  let status = $state.raw<SyncStatus | null>(null);
  let checking = $state(false);
  let switching = $state(false);
  let carefulSwitching = $state(false);
  let linking = $state(false);
  let joining = $state(false);
  // A device linked here, or one the household lists elsewhere: removing
  // that one takes it off every computer. `added` are the devices added
  // from it, which go with it unless kept; `hadRemoved` are the devices it
  // (or one added from it) had removed, which come back unless kept removed.
  let removing = $state.raw<{
    id: string;
    name: string;
    everywhere: boolean;
    added: SyncAddedFrom[];
    hadRemoved: SyncHadRemoved[];
  } | null>(null);
  let removePending = $state(false);
  let removeFailed = $state(false);
  let planning = $state<string | null>(null);
  /** The devices added from the one being removed, by id: true keeps it. */
  let keep = $state<Record<string, boolean>>({});
  /** The devices it had removed, by id: true keeps it removed. */
  let keepRemoved = $state<Record<string, boolean>>({});
  let allowing = $state<string | null>(null);
  let bringing = $state<string | null>(null);
  let bringButtons: Record<string, HTMLButtonElement | undefined> = $state({});
  let awayRows: Record<string, HTMLElement | undefined> = $state({});
  let removeButtons: Record<string, HTMLButtonElement | undefined> = $state({});
  let allowButtons: Record<string, HTMLButtonElement | undefined> = $state({});
  let deviceRows: Record<string, HTMLElement | undefined> = $state({});
  let startingOver = $state(false);
  let startOverPending = $state(false);
  let startOverFailed = $state(false);
  /** The computer whose rooms this one follows, when it does; read as Start over opens. */
  let following = $state<{ keeper: string | null } | null>(null);
  let deciding = $state<string | null>(null);
  let removed = $state.raw<SyncRemoved[]>([]);
  let restoring = $state<string | null>(null);
  let restoreFailed = $state<string | null>(null);
  let restoreButtons: Record<string, HTMLButtonElement | undefined> = $state({});
  let removedEmpty = $state<HTMLElement | undefined>();
  let epoch = 0;
  const uid = $props.id();
  let removedEpoch = 0;

  async function readRemoved() {
    const at = ++removedEpoch;
    try {
      const next = await commands.syncRemoved();
      if (at === removedEpoch) removed = next;
    } catch {
      // The last known list stands.
    }
  }

  async function restore(entry: SyncRemoved) {
    if (restoring) return;
    const at = removed.findIndex((held) => held.id === entry.id);
    const next = removed[at + 1] ?? removed[at - 1];
    restoring = entry.id;
    restoreFailed = null;
    const done = await commands.syncRestore(entry.id).catch(() => false);
    restoring = null;
    if (!done) {
      restoreFailed = entry.id;
      return;
    }
    notices.show(copy.restored(entry.name));
    await readRemoved();
    await tick();
    // The row is gone: focus goes to the row that took its place.
    (next ? restoreButtons[next.id] : removedEmpty)?.focus();
  }

  async function read() {
    const at = ++epoch;
    checking = true;
    try {
      const next = await commands.syncStatus();
      if (at === epoch) status = next;
    } catch {
      // The last known answer stands.
    } finally {
      if (at === epoch) checking = false;
    }
  }

  async function setEnabled(enabled: boolean) {
    switching = true;
    const at = ++epoch;
    try {
      const next = await commands.syncSetEnabled(enabled);
      if (at === epoch) status = next;
    } catch {
      // The switch shows what the Mac holds, so it springs back.
    } finally {
      switching = false;
    }
  }

  async function setCareful(careful: boolean) {
    carefulSwitching = true;
    const at = ++epoch;
    try {
      const next = await commands.syncSetCarefulDeletes(careful);
      if (at === epoch) status = next;
    } catch {
      // The switch shows what the Mac holds, so it springs back.
    } finally {
      carefulSwitching = false;
    }
  }

  /** Reads what removing a device would do, then asks. A device that was
   *  here first is never offered for removal. */
  async function askRemove(id: string, name: string, everywhere: boolean) {
    if (planning) return;
    planning = id;
    const plan = await commands.syncDeviceRemovePlan(id).catch(() => null);
    planning = null;
    if (!plan) {
      notices.show(m.sync_remove_failed());
      return;
    }
    if (!plan.allowed) {
      notices.show(m.sync_remove_here_first({ name }));
      void read();
      return;
    }
    removeFailed = false;
    // Nothing is kept, or kept removed, unless the person checks it.
    keep = Object.fromEntries(plan.added.map((device) => [device.id, false]));
    keepRemoved = Object.fromEntries(plan.had_removed.map((device) => [device.id, false]));
    removing = { id, name, everywhere, added: plan.added, hadRemoved: plan.had_removed };
  }

  async function remove() {
    const device = removing;
    if (!device || removePending) return;
    removePending = true;
    removeFailed = false;
    const kept = device.added.filter((added) => keep[added.id]).map((added) => added.id);
    const stay = device.hadRemoved
      .filter((gone) => gone.can_keep_removed && keepRemoved[gone.id])
      .map((gone) => gone.id);
    const outcome = await commands
      .syncDeviceRemove(device.id, kept, stay)
      .catch(() => ({ kind: "failed" }) as const);
    removePending = false;
    if (outcome.kind === "failed") {
      removeFailed = true;
      return;
    }
    removing = null;
    if (outcome.kind === "done") notices.show(m.sync_removed({ name: device.name }));
    else if (outcome.kind === "here_first")
      notices.show(m.sync_remove_here_first({ name: outcome.name ?? device.name }));
    else notices.show(m.sync_remove_unknown());
    void read();
  }

  /** Lets a computer that can no longer add devices add them again. */
  async function allowAgain(id: string, name: string) {
    if (allowing) return;
    allowing = id;
    const done = await commands.syncDeviceAllow(id).catch(() => false);
    allowing = null;
    if (!done) {
      notices.show(m.sync_allow_again_failed({ name }));
      await tick();
      allowButtons[id]?.focus();
      return;
    }
    notices.show(m.sync_allowed_again({ name }));
    await read();
    await tick();
    // The button is gone: the focus goes to the row's Remove, or the row.
    (removeButtons[id] ?? deviceRows[id])?.focus();
  }

  /** Brings back a device that left, was removed or went with its adder. */
  async function bringBack(away: SyncAway) {
    if (bringing) return;
    const id = away.device.id;
    const name = namedIn(away.device, away.kind);
    const list = status?.away ?? [];
    const at = list.findIndex((each) => each.device.id === id);
    const next = list[at + 1] ?? list[at - 1];
    bringing = id;
    const done = await commands.syncDeviceBringBack(id).catch(() => false);
    bringing = null;
    if (!done) {
      notices.show(lead(m.sync_away_back_failed({ name }), away.device));
      await tick();
      bringButtons[id]?.focus();
      return;
    }
    notices.show(lead(m.sync_away_back({ name }), away.device));
    await read();
    await tick();
    // The row has moved up to the devices that sync: the focus follows it,
    // or else goes to the row that took its place.
    const nextId = next?.device.id;
    (
      removeButtons[id] ??
      deviceRows[id] ??
      (nextId ? (bringButtons[nextId] ?? awayRows[nextId]) : undefined)
    )?.focus();
  }

  async function askStartOver() {
    if (startingOver) return;
    const rooms = await commands.syncRooms().catch(() => null);
    following = rooms?.offered && rooms.on ? { keeper: rooms.keeper } : null;
    startOverFailed = false;
    startingOver = true;
  }

  async function startOver() {
    if (startOverPending) return;
    startOverPending = true;
    startOverFailed = false;
    const done = await commands.syncStartOver().catch(() => false);
    startOverPending = false;
    if (!done) {
      startOverFailed = true;
      return;
    }
    startingOver = false;
    notices.show(m.sync_started_over());
    void read();
    void readRemoved();
  }

  async function approve(request: SyncLinkRequest) {
    if (deciding) return;
    deciding = request.id;
    const result = await commands.syncLinkApprove(request.id).catch(() => "gone" as const);
    deciding = null;
    if (result === "approved") notices.show(m.sync_allowed({ name: request.name }));
    else if (result === "contested") notices.show(m.sync_contested());
    else notices.show(m.sync_request_gone());
    void read();
  }

  async function reject(request: SyncLinkRequest) {
    if (deciding) return;
    deciding = request.id;
    const rejected = await commands.syncLinkCancel(request.id).catch(() => false);
    deciding = null;
    notices.show(rejected ? m.sync_not_allowed({ name: request.name }) : m.sync_request_gone());
    void read();
  }

  onMount(() => {
    void read();
    void readRemoved();
    const reread = () => {
      void read();
      void readRemoved();
    };
    const rereadRemoved = () => void readRemoved();
    window.addEventListener("focus", reread);
    window.addEventListener(devices.DEVICES_CHANGED, rereadRemoved);
    return () => {
      window.removeEventListener("focus", reread);
      window.removeEventListener(devices.DEVICES_CHANGED, rereadRemoved);
    };
  });

  const connected = $derived(status?.tailscale === "connected");
  const tailscaleText = $derived.by(() => {
    if (!status) return copy.checking;
    if (status.tailscale === "connected")
      return copy.tailscaleState.connected(status.mac_name ?? "");
    return copy.tailscaleState[status.tailscale];
  });
  const linkBlocked = $derived(
    !status
      ? null
      : !status.enabled
        ? m.sync_link_needs_sync()
        : !connected
          ? m.sync_link_needs_tailscale()
          : status.full
            ? m.sync_link_full()
            : null,
  );
  const now = $derived.by(() => {
    void status;
    return Math.floor(Date.now() / 1000);
  });
  // Only the computer that keeps the rooms takes devices and holds what
  // synced deletes removed; one that joined it shows neither.
  const hosts = $derived(status?.hosts ?? true);
  // On a computer that joined another, a removal from every computer takes
  // hold on the computer that keeps the rooms only once it hears of it.
  const removeDescription = $derived(
    !removing?.everywhere
      ? m.sync_remove_body()
      : !hosts && status?.keeper
        ? m.sync_remove_everywhere_later({ name: status.keeper })
        : m.sync_remove_everywhere(),
  );

  const deviceIcon = (kind: string | null) => (isComputer(kind) ? ComputerIcon : SmartPhone01Icon);

  function deviceState(device: SyncDevice): string {
    if (!device.last_seen) return m.sync_waiting_device();
    if (now - device.last_seen < AWAKE_SECONDS) return m.sync_awake();
    return m.sync_last_synced({ when: agoIn(device.last_seen, now) });
  }

  const otherName = (other: SyncOther) => other.name ?? m.sync_other_unnamed();

  const kindName = (kind: string | null) => (kind ? kindLabel(kind) : m.sync_unnamed_device());
  // A name this computer cannot vouch for is said as the device's own claim:
  // on its own ("calls itself …"), or inside a sentence ("a device that
  // calls itself …").
  const ownName = (named: { name: string | null; vouched: boolean }, kind: string | null) =>
    named.name === null
      ? kindName(kind)
      : named.vouched
        ? named.name
        : m.sync_calls_itself({ name: named.name });
  const addedName = (device: SyncAddedFrom) => ownName(device, device.kind);
  const nameIn = (name: string, vouched: boolean) =>
    vouched ? name : m.sync_names_itself({ name });
  const namedIn = (named: SyncNamed | SyncHadRemoved, kind: string | null) =>
    named.name === null ? kindName(kind) : nameIn(named.name, named.vouched);
  /** The name of a "by" device inside a sentence, or null when it has none. */
  const byIn = (by: SyncNamed | null) => (by?.name ? nameIn(by.name, by.vouched) : null);
  /** A sentence that starts with a device's own words ("a device that calls
   *  itself …") starts with a capital; a name this computer gave is left as
   *  it is, so `named` counts only when it is not vouched for. */
  function lead(text: string, named: { name: string | null; vouched: boolean } | null): string {
    if (!named?.name || named.vouched) return text;
    if (!text.startsWith(m.sync_names_itself({ name: named.name }))) return text;
    const [first = ""] = text;
    return first.toLocaleUpperCase(formatLocale()) + text.slice(first.length);
  }
  const conjunction = (names: string[]) =>
    new Intl.ListFormat(undefined, { type: "conjunction" }).format(names);
  const addedList = (added: SyncAddedFrom[]) => conjunction(added.map(addedName));

  /** A day and month, with the year only when it is not this year. */
  function dayText(seconds: number): string {
    const date = new Date(seconds * 1000);
    const withYear = date.getFullYear() !== new Date().getFullYear();
    return new Intl.DateTimeFormat(undefined, {
      day: "numeric",
      month: "long",
      ...(withYear ? { year: "numeric" } : {}),
    }).format(date);
  }

  /** What it is, where and when it was added; what is not known is left out. */
  function addedLine(device: SyncAddedFrom): string {
    // A device with no name already shows its kind as its name.
    const kind = device.kind && device.name !== null ? kindLabel(device.kind) : null;
    const by = device.by === null ? null : nameIn(device.by, device.by_vouched);
    const date = device.added_at === null ? null : dayText(device.added_at);
    if (kind) {
      if (by && date) return m.sync_added_kind_by_on({ kind, by, date });
      if (by) return m.sync_added_kind_by({ kind, by });
      if (date) return m.sync_added_kind_on({ kind, date });
      return kind;
    }
    if (by && date) return m.sync_added_by_on({ by, date });
    if (by) return m.sync_added_by({ by });
    if (date) return m.sync_added_on({ date });
    return "";
  }

  const goneName = (device: SyncHadRemoved) => namedIn(device, device.kind);
  type RemovedGroup = {
    key: string;
    by: { name: string | null; vouched: boolean };
    devices: SyncHadRemoved[];
  };
  /** The devices it had removed, by the device that removed each. */
  function removedBy(gone: SyncHadRemoved[]): RemovedGroup[] {
    const groups: RemovedGroup[] = [];
    for (const device of gone) {
      const by = { name: device.by, vouched: device.by_vouched };
      const key = `${device.by_vouched}:${device.by ?? ""}`;
      const group = groups.find((each) => each.key === key);
      if (group) group.devices.push(device);
      else groups.push({ key, by, devices: [device] });
    }
    return groups;
  }
  const removedByLegend = (group: RemovedGroup, name: string) => {
    const list = conjunction(group.devices.map(goneName));
    const by = group.by.name;
    return by
      ? lead(m.sync_had_removed_list({ by: nameIn(by, group.by.vouched), list, name }), group.by)
      : m.sync_had_removed_list_unnamed({ list, name });
  };

  /** Why a device is away, in words: who removed it and when, or why the
   *  device that added it, or uses its key, keeps it out. */
  function awayReason(away: SyncAway): string {
    const by = byIn(away.by);
    const date = away.at === null ? null : dayText(away.at);
    switch (away.why) {
      case "left":
        return date ? m.sync_away_left_on({ date }) : m.sync_away_left();
      case "removed":
        if (by && date) return m.sync_away_removed_by_on({ by, date });
        if (by) return m.sync_away_removed_by({ by });
        return date ? m.sync_away_removed_on({ date }) : m.sync_away_removed();
      case "adder_gone":
        if (!by) return m.sync_away_adder_unnamed();
        if (away.by_away === "removed") return m.sync_away_adder_removed({ by });
        if (away.by_away === "left") return m.sync_away_adder_left({ by });
        return m.sync_away_adder_gone({ by });
      case "key_held":
        return by ? lead(m.sync_away_key_held({ by }), away.by) : m.sync_away_key_held_unnamed();
    }
  }

  /** Why this computer offers no Bring back, and what would. */
  function awayHow(away: SyncAway): string {
    const by = byIn(away.by);
    switch (away.why) {
      case "left":
        return m.sync_away_left_how();
      case "removed":
        return m.sync_away_removed_how();
      case "adder_gone":
        return by ? m.sync_away_adder_only({ by }) : m.sync_away_cannot();
      case "key_held":
        return by ? m.sync_away_key_how({ by }) : m.sync_away_cannot();
    }
  }
  const allowsAgain = (id: string) => status?.allow_again.includes(id) ?? false;

  // Start over leaves the group: offered once this computer has one.
  const grouped = $derived(
    !!status && (status.devices.length > 0 || status.others.length > 0 || !!status.keeper),
  );
  const startOverText = $derived(
    !following
      ? m.sync_start_over_body()
      : `${m.sync_start_over_body()} ${
          following.keeper
            ? m.sync_start_over_rooms({ name: following.keeper })
            : m.sync_start_over_rooms_unnamed()
        }`,
  );

  function otherState(other: SyncOther): string {
    const name = otherName(other);
    switch (other.state) {
      case "awake":
        return m.sync_awake();
      case "away":
        return other.last_seen
          ? m.sync_other_last_seen({ when: agoIn(other.last_seen, now) })
          : m.sync_other_not_heard();
      case "refused":
        return m.sync_other_refused({ name });
      case "sync_off":
        return m.sync_other_sync_off({ name });
      case "through":
        return other.via ? m.sync_other_through({ via: other.via }) : m.sync_other_not_heard();
    }
  }

  const words = (...parts: (string | null | undefined)[]) => parts.filter(Boolean).join(" · ");
</script>

{#if status && !status.available}
  <p class="sync-note" role="alert">{m.sync_join_refusal_unavailable()}</p>
{:else}
  {#if status?.clock_off_minutes}
    <p class="sync-warning">
      <Icon icon={Alert02Icon} size={16} strokeWidth={1.5} />
      <span>{m.sync_clock_off({ minutes: status.clock_off_minutes })}</span>
    </p>
  {/if}
  <SettingsGroup title={m.sync_computer_title()} description={copy.macNote}>
    {#if status?.computer}
      <ComputerName
        computer={status.computer}
        onrenamed={(computer) => {
          if (status) status = { ...status, computer };
        }}
      />
    {/if}
    <SettingsRow settingId="sync.tailscale" title={copy.tailscale} description={tailscaleText}>
      <div class="tailscale">
        <span class="dot" data-on={connected} aria-hidden="true"></span>
        <Button size="compact" variant="ghost" pending={checking} onclick={() => void read()}>
          {copy.checkAgain}
        </Button>
      </div>
    </SettingsRow>
    <SettingsRow settingId="sync.enabled" title={copy.syncTitle} description={copy.syncHelp}>
      <Switch
        label={copy.syncTitle}
        labelHidden
        checked={status?.enabled ?? false}
        disabled={!status || switching}
        onchange={(value) => void setEnabled(value)}
      />
    </SettingsRow>
    {#if hosts}
      <SettingsRow
        settingId="sync.careful-deletes"
        title={copy.carefulTitle}
        description={copy.carefulHelp}
      >
        <Switch
          label={copy.carefulTitle}
          labelHidden
          checked={status?.careful_deletes ?? false}
          disabled={!status || carefulSwitching}
          onchange={(value) => void setCareful(value)}
        />
      </SettingsRow>
    {/if}
  </SettingsGroup>

  {#if hosts && status?.requests.length}
    <SettingsGroup title={m.sync_requests_title()} description={m.sync_requests_note()}>
      {#each status.requests as request (request.id)}
        {@const computer = isComputer(request.model)}
        <div class="device-row request">
          <span class="tile" aria-hidden="true">
            <Icon icon={deviceIcon(request.model)} size={17} strokeWidth={1.5} />
          </span>
          <div class="copy">
            <h3>{request.name}</h3>
            <p>
              {#if computer}
                {m.sync_request_computer({ name: request.name, model: request.model ?? "" })}
                {m.sync_request_check({ code: request.code })}
              {:else}
                {m.sync_request_device()}
                {m.sync_request_check({ code: request.code })}
                {#if request.model}{m.sync_request_model({ model: request.model })}{/if}
              {/if}
            </p>
            {#if request.contested}<p class="sync-error" role="alert">{m.sync_contested()}</p>{/if}
          </div>
          <Button
            size="compact"
            variant="ghost"
            aria-label={m.sync_dont_allow_label({ name: request.name })}
            pending={deciding === request.id}
            disabled={!!deciding}
            onclick={() => void reject(request)}
          >
            {m.sync_dont_allow()}
          </Button>
          <Button
            size="compact"
            variant="primary"
            aria-label={m.sync_allow_label({ name: request.name })}
            disabled={!!deciding || request.contested}
            onclick={() => void approve(request)}
          >
            {m.sync_allow()}
          </Button>
        </div>
      {/each}
    </SettingsGroup>
  {/if}

  <SettingsGroup title={m.sync_devices_title()} description={m.sync_devices_note()}>
    {#if status?.keeper}
      <p class="device-note">{m.sync_keeper({ name: status.keeper })}</p>
    {:else if status?.own_rooms}
      <p class="device-note">{m.sync_own_rooms()}</p>
    {/if}
    {#each status?.devices ?? [] as device (device.id)}
      <div class="device-row" tabindex="-1" bind:this={deviceRows[device.id]}>
        <span class="tile" aria-hidden="true">
          <Icon icon={deviceIcon(device.kind)} size={17} strokeWidth={1.5} />
        </span>
        <div class="copy">
          <h3>{device.name}</h3>
          <p>{words(device.kind ? kindLabel(device.kind) : null, deviceState(device))}</p>
          {#if allowsAgain(device.id)}<p class="allow-again">
              {m.sync_allow_again_line({ name: device.name })}
            </p>{/if}
        </div>
        {#if allowsAgain(device.id)}
          {@render allowAgainButton(device.id, device.name)}
        {/if}
        <Button
          size="compact"
          variant="ghost"
          aria-label={m.sync_remove_label({ name: device.name })}
          bind:ref={removeButtons[device.id]}
          pending={planning === device.id}
          onclick={() => void askRemove(device.id, device.name, false)}
        >
          {m.sync_remove()}
        </Button>
      </div>
    {/each}
    {#each status?.others ?? [] as other (other.id)}
      {@const name = otherName(other)}
      <div
        class="device-row"
        data-state={other.state}
        tabindex="-1"
        bind:this={deviceRows[other.id]}
      >
        <span class="tile" aria-hidden="true">
          <Icon icon={deviceIcon(other.kind)} size={17} strokeWidth={1.5} />
        </span>
        <div class="copy">
          <h3>{name}</h3>
          <p>{words(other.kind ? kindLabel(other.kind) : null, otherState(other))}</p>
          {#if other.here_first}<p class="here-first">
              {other.name ? m.sync_here_first({ name: other.name }) : m.sync_here_first_unnamed()}
            </p>{/if}
          {#if allowsAgain(other.id)}<p class="allow-again">
              {m.sync_allow_again_line({ name })}
            </p>{/if}
        </div>
        {#if allowsAgain(other.id)}
          {@render allowAgainButton(other.id, name)}
        {/if}
        {#if !other.here_first}
          <Button
            size="compact"
            variant="ghost"
            aria-label={m.sync_remove_label({ name })}
            bind:ref={removeButtons[other.id]}
            pending={planning === other.id}
            onclick={() => void askRemove(other.id, name, true)}
          >
            {m.sync_remove()}
          </Button>
        {/if}
      </div>
    {/each}
    {#if status && !status.devices.length && !status.others.length}
      <p class="device-empty">{m.sync_no_devices()}</p>
    {/if}
    {#if hosts}
      <div class="device-row device-add" data-setting="sync.link">
        <span class="tile add" aria-hidden="true">
          <Icon icon={Add01Icon} size={17} strokeWidth={1.5} />
        </span>
        <div class="copy">
          <h3>{m.sync_add_title()}</h3>
          <p>{linkBlocked ?? m.sync_add_description()}</p>
        </div>
        <Button size="compact" disabled={!status || !!linkBlocked} onclick={() => (linking = true)}>
          {m.sync_add_title()}
        </Button>
      </div>
    {/if}
    <div class="device-row device-add" data-setting="sync.join">
      <span class="tile add" aria-hidden="true">
        <Icon icon={Link01Icon} size={17} strokeWidth={1.5} />
      </span>
      <div class="copy">
        <h3>{m.sync_join_title()}</h3>
        <p>{m.sync_join_row()}</p>
      </div>
      <Button size="compact" disabled={!status} onclick={() => (joining = true)}>
        {m.sync_join_title()}
      </Button>
    </div>
    {#if grouped}
      <div class="device-row device-add" data-setting="sync.start-over">
        <span class="tile add" aria-hidden="true">
          <Icon icon={RefreshIcon} size={17} strokeWidth={1.5} />
        </span>
        <div class="copy">
          <h3>{m.sync_start_over()}</h3>
          <p>{m.sync_start_over_row()}</p>
        </div>
        <Button size="compact" variant="ghost" onclick={() => void askStartOver()}>
          {m.sync_start_over()}
        </Button>
      </div>
    {/if}
  </SettingsGroup>

  {#if status?.away.length}
    <SettingsGroup title={m.sync_away_title()}>
      <ul class="removed-list">
        {#each status.away as away (away.device.id)}
          {@const name = namedIn(away.device, away.kind)}
          {@const kind = away.kind && away.device.name !== null ? kindLabel(away.kind) : null}
          <li class="device-row" tabindex="-1" bind:this={awayRows[away.device.id]}>
            <span class="tile" aria-hidden="true">
              <Icon icon={deviceIcon(away.kind)} size={17} strokeWidth={1.5} />
            </span>
            <div class="copy">
              <h3>{ownName(away.device, away.kind)}</h3>
              <p>{words(kind, awayReason(away))}</p>
              {#if away.had_removed.length}<p>
                  {m.sync_away_had_removed({
                    list: conjunction(away.had_removed.map((gone) => namedIn(gone, null))),
                  })}
                </p>{/if}
              {#if !away.can_bring_back}<p class="away-how">{awayHow(away)}</p>{/if}
            </div>
            {#if away.can_bring_back}
              <Button
                size="compact"
                variant="ghost"
                aria-label={m.sync_away_bring_back_label({ name })}
                bind:ref={bringButtons[away.device.id]}
                pending={bringing === away.device.id}
                disabled={!!bringing}
                onclick={() => void bringBack(away)}
              >
                {m.sync_away_bring_back()}
              </Button>
            {/if}
          </li>
        {/each}
      </ul>
    </SettingsGroup>
  {/if}

  {#if hosts}
    <SettingsGroup title={copy.removedGroup} description={copy.removedNote}>
      {#if removed.length}
        <ul class="removed-list" aria-label={copy.removedGroup}>
          {#each removed as entry (entry.id)}
            <li class="device-row">
              <span class="tile" aria-hidden="true">
                <Icon
                  icon={entry.kind === "space" ? Delete02Icon : Link01Icon}
                  size={17}
                  strokeWidth={1.5}
                />
              </span>
              <div class="copy">
                <h3>{entry.name}</h3>
                <p>{copy.removedRow(entry, ago(entry.removed_at ?? 0, now))}</p>
                {#if restoreFailed === entry.id}<p class="sync-error" role="alert">
                    {copy.restoreFailed}
                  </p>{/if}
              </div>
              <Button
                size="compact"
                variant="ghost"
                bind:ref={restoreButtons[entry.id]}
                aria-label={copy.restoreLabel(entry.name)}
                pending={restoring === entry.id}
                disabled={!!restoring}
                onclick={() => void restore(entry)}
              >
                {copy.restore}
              </Button>
            </li>
          {/each}
        </ul>
      {:else}
        <p class="device-empty" tabindex="-1" bind:this={removedEmpty}>{copy.removedEmpty}</p>
      {/if}
    </SettingsGroup>
  {/if}

  <AgentWorkGroup />
  <RoomsGroup />
{/if}

{#snippet allowAgainButton(id: string, name: string)}
  <Button
    size="compact"
    variant="ghost"
    aria-label={m.sync_allow_again_label({ name })}
    bind:ref={allowButtons[id]}
    pending={allowing === id}
    disabled={!!allowing}
    onclick={() => void allowAgain(id, name)}
  >
    {m.sync_allow_again()}
  </Button>
{/snippet}

{#if status}
  <LinkDialog
    bind:open={linking}
    suggested={status.suggested_name}
    taken={status.devices.map((device) => device.name)}
    onchange={() => void read()}
  />
  <JoinDialog bind:open={joining} onjoined={() => void read()} />
{/if}

<AccountDialog
  bind:open={
    () => removing !== null,
    (open) => {
      if (!open && !removePending) removing = null;
    }
  }
  title={removing ? m.sync_remove_title({ name: removing.name }) : ""}
  description={removeDescription}
>
  <form
    onsubmit={(event) => {
      event.preventDefault();
      void remove();
    }}
  >
    {#if removing?.added.length}
      <fieldset class="keep">
        <legend>
          {m.sync_remove_added({ name: removing.name, list: addedList(removing.added) })}
        </legend>
        {#each removing.added as added (added.id)}
          {@const line = addedLine(added)}
          <div class="tick-row">
            <label class="tick">
              <input
                type="checkbox"
                bind:checked={keep[added.id]}
                disabled={removePending}
                aria-describedby={line ? `${uid}-added-${added.id}` : undefined}
              />
              <span>{addedName(added)}</span>
            </label>
            {#if line}<p class="tick-line" id={`${uid}-added-${added.id}`}>{line}</p>{/if}
          </div>
        {/each}
        <p class="keep-hint">{m.sync_remove_keep_hint()}</p>
      </fieldset>
    {/if}
    {#each removedBy(removing?.hadRemoved ?? []) as group (group.key)}
      <fieldset class="keep">
        <legend>{removedByLegend(group, removing?.name ?? "")}</legend>
        {#each group.devices as gone (gone.id)}
          {#if gone.can_keep_removed}
            <label class="tick">
              <input type="checkbox" bind:checked={keepRemoved[gone.id]} disabled={removePending} />
              <span>{m.sync_keep_removed({ name: goneName(gone) })}</span>
            </label>
          {:else}
            <p class="keep-hint">
              {lead(m.sync_comes_back_first({ name: goneName(gone) }), gone)}
            </p>
          {/if}
        {/each}
      </fieldset>
    {/each}
    {#if removeFailed}<p class="sync-error" role="alert">{m.sync_remove_failed()}</p>{/if}
    <footer>
      <Button disabled={removePending} onclick={() => (removing = null)}>
        {m.sync_computer_cancel()}
      </Button>
      <Button type="submit" variant="danger" pending={removePending}>{m.sync_remove()}</Button>
    </footer>
  </form>
</AccountDialog>

<AccountDialog
  bind:open={
    () => startingOver,
    (open) => {
      if (!open && !startOverPending) startingOver = false;
    }
  }
  title={m.sync_start_over_title()}
  description={startOverText}
>
  <form
    onsubmit={(event) => {
      event.preventDefault();
      void startOver();
    }}
  >
    <p class="sync-error" role="status">{startOverFailed ? m.sync_start_over_failed() : ""}</p>
    <footer>
      <Button disabled={startOverPending} onclick={() => (startingOver = false)}>
        {m.sync_computer_cancel()}
      </Button>
      <Button type="submit" variant="danger" pending={startOverPending}>
        {m.sync_start_over()}
      </Button>
    </footer>
  </form>
</AccountDialog>

<style>
  .sync-note {
    margin: 0 16px;
    color: var(--color-muted);
    font-size: var(--text-label);
    line-height: 1.5;
  }

  .sync-error {
    margin: 0;
    color: var(--color-danger);
    font-size: var(--text-body);
  }

  .keep {
    display: grid;
    gap: 10px;
    margin: 0 0 16px;
    padding: 0;
    border: 0;
  }

  .keep legend {
    margin-block-end: 10px;
    padding: 0;
    color: var(--color-text);
    font-size: var(--text-body);
    line-height: 1.5;
  }

  .tick {
    display: flex;
    align-items: center;
    gap: 10px;
    color: var(--color-text);
    font-size: var(--text-body);
  }

  .tick input {
    flex: none;
    inline-size: 16px;
    block-size: 16px;
    margin: 0;
    accent-color: var(--color-lit);
  }

  .tick input:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: 3px;
  }

  .copy p.allow-again,
  .copy p.away-how {
    color: var(--color-text);
  }

  .tick-row {
    display: grid;
    gap: 2px;
  }

  .tick-line {
    margin: 0;
    padding-inline-start: 26px;
    color: var(--color-muted);
    font-size: var(--text-label);
    line-height: 1.5;
  }

  .keep-hint {
    margin: 0;
    color: var(--color-muted);
    font-size: var(--text-label);
    line-height: 1.5;
  }

  .sync-warning {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    margin: 0 0 20px;
    padding: 12px 16px;
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-card);
    color: var(--color-text);
    font-size: var(--text-body);
    line-height: 1.5;
  }

  .sync-warning :global(svg) {
    flex: none;
    margin-block-start: 2px;
    color: var(--color-warning);
  }

  .device-note {
    margin: 0;
    padding: 12px 18px 4px;
    color: var(--color-text);
    font-size: var(--text-label);
    line-height: 1.5;
  }

  .tailscale {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .dot {
    flex: none;
    inline-size: 6px;
    block-size: 6px;
    border-radius: var(--radius-capsule);
    background: var(--color-warning);
  }

  .dot[data-on="true"] {
    background: var(--color-success);
  }

  .device-row {
    position: relative;
    display: flex;
    align-items: center;
    gap: 12px;
    box-sizing: border-box;
    min-height: var(--row-page);
    padding: 12px 18px 12px 14px;
  }

  .device-row + .device-row::before,
  .device-empty + .device-row::before {
    content: "";
    position: absolute;
    inset-inline: 58px 0;
    top: 0;
    height: 1px;
    background: var(--color-border);
  }

  .device-empty {
    margin: 0;
    padding: 14px 18px;
    color: var(--color-muted);
    font-size: var(--text-label);
  }

  .removed-list {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .tile {
    display: grid;
    flex: none;
    inline-size: 32px;
    block-size: 32px;
    border-radius: var(--radius-control);
    background: var(--color-fill);
    color: var(--color-text);
    place-items: center;
  }

  .tile.add {
    border: 1px dashed var(--color-border-strong);
    box-sizing: border-box;
    background: none;
    color: var(--color-muted);
  }

  .copy {
    flex: 1;
    min-width: 0;
  }

  h3 {
    margin: 0;
    overflow: hidden;
    color: var(--color-text);
    font-size: var(--text-page-title);
    font-weight: 500;
    line-height: 19px;
    letter-spacing: -0.008em;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .copy p {
    margin: 2px 0 0;
    color: var(--color-muted);
    font-size: var(--text-label);
    line-height: 1.5;
  }

  /* A row takes the focus only when its button goes away. */
  .device-row:focus {
    outline: none;
  }

  .device-row:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: -2px;
  }
</style>
