<script lang="ts">
  import { onMount, tick } from "svelte";
  import {
    commands,
    type SyncDevice,
    type SyncGone,
    type SyncLinkRequest,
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

  // Tailscale can change behind ro's back: read on open, when the
  // window comes back, and on Check again; never on a timer.
  let status = $state.raw<SyncStatus | null>(null);
  let checking = $state(false);
  let switching = $state(false);
  let carefulSwitching = $state(false);
  let linking = $state(false);
  let joining = $state(false);
  // Only the first computer removes a device, linked here or listed
  // elsewhere: it stops syncing with every device of the group.
  type Removing = {
    id: string;
    name: string;
    lastSeen: number | null;
    /** The device gave itself the name: the question says so. */
    claimed: boolean;
    /** Its kind and place in the group, as its row says them. */
    facts: string;
  };
  let removing = $state.raw<Removing | null>(null);
  let removePending = $state(false);
  let removeFailed = $state(false);
  // On any other computer, a device linked here can stop syncing here.
  let stopping = $state.raw<{ id: string; name: string; localOnly: boolean } | null>(null);
  let stopPending = $state(false);
  let stopFailed = $state(false);
  // On any other computer, this computer can leave the group.
  let leavingAsked = $state(false);
  let leavePending = $state(false);
  let leaveFailed = $state(false);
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

  async function remove() {
    const device = removing;
    if (!device || removePending) return;
    removePending = true;
    removeFailed = false;
    const outcome = await commands
      .syncDeviceRemove(device.id)
      .catch(() => ({ kind: "failed" }) as const);
    removePending = false;
    if (outcome.kind === "failed") {
      removeFailed = true;
      return;
    }
    removing = null;
    if (outcome.kind === "done") notices.show(m.sync_removed({ name: device.name }));
    else if (outcome.kind === "not_first") notices.show(removeOnFirst());
    else notices.show(m.sync_remove_unknown());
    void read();
  }

  function askRemove(device: SyncDevice | SyncOther, place: string | null) {
    removeFailed = false;
    removing = {
      id: device.id,
      name: device.name ?? m.sync_other_unnamed(),
      lastSeen: device.last_seen,
      claimed: claimed(device),
      facts: words(device.kind ? kindLabel(device.kind) : m.sync_gone_kind_unknown(), place),
    };
  }

  /** The removal question names when the device last synced, or that it never did. */
  const removeBody = (device: { name: string; lastSeen: number | null }) =>
    device.lastSeen
      ? m.sync_remove_body_synced({ name: device.name, when: agoIn(device.lastSeen, now) })
      : m.sync_remove_body_never({ name: device.name });

  function askStop(device: SyncDevice) {
    stopFailed = false;
    stopping = { id: device.id, name: device.name, localOnly: device.local_only };
  }

  /** Cuts the link here at once; the device keeps its place in the group. */
  async function stopHere() {
    const device = stopping;
    if (!device || stopPending) return;
    stopPending = true;
    stopFailed = false;
    const done = await commands.syncDeviceStopHere(device.id).catch(() => null);
    stopPending = false;
    if (done === null) {
      stopFailed = true;
      return;
    }
    stopping = null;
    notices.show(done ? m.sync_stopped_here({ name: device.name }) : m.sync_remove_unknown());
    void read();
  }

  function askLeave() {
    leaveFailed = false;
    leavingAsked = true;
  }

  /** Writes this computer's leave; the first computer takes it at the next exchange. */
  async function leave() {
    if (leavePending) return;
    leavePending = true;
    leaveFailed = false;
    const done = await commands.syncLeave().catch(() => false);
    leavePending = false;
    if (!done) {
      leaveFailed = true;
      return;
    }
    leavingAsked = false;
    notices.show(leavingText());
    void read();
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
        : status.group_full
          ? m.sync_group_full()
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
  // Only the computer that keeps the rooms holds what synced deletes
  // removed; one that joined it does not.
  const hosts = $derived(status?.hosts ?? true);
  // Only the first computer adds and removes devices. Every other computer
  // says where that is done.
  const first = $derived(status?.first ?? true);
  const firstName = $derived(status?.first_name ?? null);
  const firstAdds = () =>
    firstName ? m.sync_first_adds({ name: firstName }) : m.sync_first_adds_unnamed();
  const removeOnFirst = () =>
    firstName ? m.sync_remove_on_first({ name: firstName }) : m.sync_remove_on_first_unnamed();
  const localOnly = () =>
    firstName ? m.sync_local_only({ name: firstName }) : m.sync_local_only_unnamed();
  const leavingText = () =>
    firstName ? m.sync_leaving({ name: firstName }) : m.sync_leaving_unnamed();
  const leaveBody = $derived(
    firstName ? m.sync_leave_body({ name: firstName }) : m.sync_leave_body_unnamed(),
  );
  // It joined another computer and has not heard its first computer yet: a
  // leave could not reach one, so none is offered.
  const unanswered = $derived.by(() => {
    if (!status || status.leaving || status.first_answer === "settled") return null;
    return status.first_answer === "waiting" ? m.sync_first_waiting() : m.sync_first_never();
  });
  const ownName = $derived(status?.computer?.name ?? m.sync_computer_title());

  const deviceIcon = (kind: string | null) => (isComputer(kind) ? ComputerIcon : SmartPhone01Icon);

  function deviceState(device: SyncDevice): string {
    if (!device.last_seen) return m.sync_waiting_device();
    if (now - device.last_seen < AWAKE_SECONDS) return m.sync_awake();
    return m.sync_last_synced({ when: agoIn(device.last_seen, now) });
  }

  const otherName = (other: SyncOther) => other.name ?? m.sync_other_unnamed();
  // A name this computer did not give is said as the device's own claim.
  const claimed = (device: SyncDevice | SyncOther) => device.name !== null && !device.vouched;
  const deviceTitle = (device: SyncDevice | SyncOther) =>
    claimed(device)
      ? m.sync_calls_itself({ name: device.name ?? "" })
      : (device.name ?? m.sync_other_unnamed());
  const removeLabel = (device: SyncDevice | SyncOther) =>
    claimed(device)
      ? m.sync_remove_label_claimed({ name: device.name ?? "" })
      : m.sync_remove_label({ name: device.name ?? m.sync_other_unnamed() });
  /** Where a device not linked here stands in the group. */
  const placeOf = (other: SyncOther) =>
    other.first
      ? m.sync_first_computer()
      : other.via
        ? m.sync_other_through({ via: other.via })
        : null;

  const keeperLine = (keeper: string) =>
    status?.keeper_vouched === false
      ? m.sync_keeper_claimed({ name: keeper })
      : m.sync_keeper({ name: keeper });

  /** A phone that asks while a device of its kind is linked: that device, and
   *  when it last synced. Just the facts; it replaces nothing. */
  function alsoHere(request: SyncLinkRequest): string | null {
    const kind = request.model?.toLowerCase();
    if (!kind || isComputer(kind)) return null;
    const same = status?.devices.find((device) => device.kind?.toLowerCase() === kind);
    if (!same) return null;
    return same.last_seen
      ? m.sync_request_also_here({ name: same.name, when: agoIn(same.last_seen, now) })
      : m.sync_request_also_here_never({ name: same.name });
  }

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

  // A name this computer did not give is said as the device's own claim.
  function goneName(gone: SyncGone): string {
    if (gone.name === null) return gone.kind ? kindLabel(gone.kind) : m.sync_unnamed_device();
    return gone.vouched ? gone.name : m.sync_calls_itself({ name: gone.name });
  }

  /** Its kind, unless the name already says it, and when it left or was removed. */
  function goneLine(gone: SyncGone): string {
    const kind =
      gone.name === null && gone.kind
        ? null
        : gone.kind
          ? kindLabel(gone.kind)
          : m.sync_gone_kind_unknown();
    const date = gone.at === null ? null : dayText(gone.at);
    const when = gone.left
      ? date
        ? m.sync_gone_left_on({ date })
        : m.sync_gone_left()
      : date
        ? m.sync_gone_removed_on({ date })
        : m.sync_gone_removed();
    return words(kind, when);
  }

  // Start over leaves the group: offered once this computer has one.
  const grouped = $derived(
    !!status &&
      (!status.first || status.devices.length > 0 || status.others.length > 0 || !!status.keeper),
  );
  const startOverText = $derived.by(() => {
    const body = first ? m.sync_start_over_body() : m.sync_start_over_body_other();
    if (!following) return body;
    return `${body} ${
      following.keeper
        ? m.sync_start_over_rooms({ name: following.keeper })
        : m.sync_start_over_rooms_unnamed()
    }`;
  });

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
      case "outdated":
        return m.sync_other_outdated({ name });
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

  {#if (first || hosts) && status?.requests.length}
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
            {#if alsoHere(request)}<p>{alsoHere(request)}</p>{/if}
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
    {#if status?.no_first}
      <p class="device-note" role="status">{m.sync_no_first()}</p>
    {/if}
    {#if status?.keeper}
      <p class="device-note">{keeperLine(status.keeper)}</p>
    {:else if status?.own_rooms}
      <p class="device-note">{m.sync_own_rooms()}</p>
    {/if}
    {#if status && !first && !status.no_first}
      <p class="device-note" role={unanswered ? "status" : undefined}>
        {unanswered ?? firstAdds()}
      </p>
      <div class="device-row" data-setting="sync.leave">
        <span class="tile" aria-hidden="true">
          <Icon icon={ComputerIcon} size={17} strokeWidth={1.5} />
        </span>
        <div class="copy">
          <h3>{ownName}</h3>
          <p>{m.sync_computer_title()}</p>
          {#if status.leaving}<p class="how" role="status">
              {leavingText()}
              {m.sync_leaving_stuck()}
            </p>{/if}
        </div>
        {#if !status.leaving && !unanswered}
          <Button
            size="compact"
            variant="ghost"
            aria-label={m.sync_leave_label()}
            onclick={askLeave}
          >
            {m.sync_leave()}
          </Button>
        {/if}
      </div>
    {/if}
    {#each status?.devices ?? [] as device (device.id)}
      <div class="device-row">
        <span class="tile" aria-hidden="true">
          <Icon icon={deviceIcon(device.kind)} size={17} strokeWidth={1.5} />
        </span>
        <div class="copy">
          <h3>{deviceTitle(device)}</h3>
          <p>{words(device.kind ? kindLabel(device.kind) : null, deviceState(device))}</p>
          {#if !first && !status?.no_first && !unanswered}<p class="how">
              {device.local_only ? localOnly() : removeOnFirst()}
            </p>{/if}
        </div>
        {#if first}
          <Button
            size="compact"
            variant="ghost"
            aria-label={removeLabel(device)}
            onclick={() => askRemove(device, null)}
          >
            {m.sync_remove()}
          </Button>
        {:else}
          <Button
            size="compact"
            variant="ghost"
            aria-label={m.sync_stop_here_label({ name: device.name })}
            onclick={() => askStop(device)}
          >
            {m.sync_stop_here()}
          </Button>
        {/if}
      </div>
    {/each}
    {#each status?.others ?? [] as other (other.id)}
      <div class="device-row" data-state={other.state}>
        <span class="tile" aria-hidden="true">
          <Icon icon={deviceIcon(other.kind)} size={17} strokeWidth={1.5} />
        </span>
        <div class="copy">
          <h3>{deviceTitle(other)}</h3>
          <p>
            {words(
              other.kind ? kindLabel(other.kind) : null,
              other.first ? m.sync_first_computer() : null,
              otherState(other),
            )}
          </p>
          {#if !first && !other.first && !status?.no_first && !unanswered}<p class="how">
              {removeOnFirst()}
            </p>{/if}
        </div>
        {#if first}
          <Button
            size="compact"
            variant="ghost"
            aria-label={removeLabel(other)}
            onclick={() => askRemove(other, placeOf(other))}
          >
            {m.sync_remove()}
          </Button>
        {/if}
      </div>
    {/each}
    {#if status && !status.devices.length && !status.others.length}
      <p class="device-empty">{m.sync_no_devices()}</p>
    {/if}
    {#if first}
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
          <p>{first ? m.sync_start_over_row() : m.sync_start_over_row_other()}</p>
        </div>
        <Button size="compact" variant="ghost" onclick={() => void askStartOver()}>
          {m.sync_start_over()}
        </Button>
      </div>
    {/if}
  </SettingsGroup>

  {#if status?.gone.length}
    <SettingsGroup title={m.sync_gone_title()}>
      <ul class="removed-list" aria-label={m.sync_gone_title()}>
        {#each status.gone as gone (gone.id)}
          <li class="device-row">
            <span class="tile" aria-hidden="true">
              <Icon icon={deviceIcon(gone.kind)} size={17} strokeWidth={1.5} />
            </span>
            <div class="copy">
              <h3>{goneName(gone)}</h3>
              <p>{goneLine(gone)}</p>
            </div>
          </li>
        {/each}
      </ul>
      <p class="device-note gone-how">{m.sync_gone_how()}</p>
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

{#if status}
  <LinkDialog
    bind:open={linking}
    suggested={status.suggested_name}
    {firstName}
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
  title={removing
    ? removing.claimed
      ? m.sync_remove_title_claimed({ name: removing.name })
      : m.sync_remove_title({ name: removing.name })
    : ""}
  description={removing ? words(removing.facts, removeBody(removing)) : ""}
>
  <form
    onsubmit={(event) => {
      event.preventDefault();
      void remove();
    }}
  >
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
    () => stopping !== null,
    (open) => {
      if (!open && !stopPending) stopping = null;
    }
  }
  title={stopping ? m.sync_stop_here_title({ name: stopping.name }) : ""}
  description={stopping
    ? stopping.localOnly
      ? m.sync_stop_here_body_local({ name: stopping.name })
      : m.sync_stop_here_body({ name: stopping.name })
    : ""}
>
  <form
    onsubmit={(event) => {
      event.preventDefault();
      void stopHere();
    }}
  >
    {#if stopFailed}<p class="sync-error" role="alert">{m.sync_stop_here_failed()}</p>{/if}
    <footer>
      <Button disabled={stopPending} onclick={() => (stopping = null)}>
        {m.sync_computer_cancel()}
      </Button>
      <Button type="submit" variant="danger" pending={stopPending}>{m.sync_stop_here()}</Button>
    </footer>
  </form>
</AccountDialog>

<AccountDialog
  bind:open={
    () => leavingAsked,
    (open) => {
      if (!open && !leavePending) leavingAsked = false;
    }
  }
  title={m.sync_leave_title()}
  description={leaveBody}
>
  <form
    onsubmit={(event) => {
      event.preventDefault();
      void leave();
    }}
  >
    {#if leaveFailed}<p class="sync-error" role="alert">{m.sync_leave_failed()}</p>{/if}
    <footer>
      <Button disabled={leavePending} onclick={() => (leavingAsked = false)}>
        {m.sync_computer_cancel()}
      </Button>
      <Button type="submit" variant="danger" pending={leavePending}>{m.sync_leave()}</Button>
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

  .copy p.how {
    color: var(--color-text);
  }

  .gone-how {
    padding-block-end: 14px;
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
</style>
