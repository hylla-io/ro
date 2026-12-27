<script lang="ts">
  import { commands, type SyncOwnRoom, type SyncRooms } from "$shared/ipc/bindings";
  import * as m from "$shared/i18n/messages";
  import { deviceName } from "$shared/lib/shown-name";
  import Button from "$shared/ui/Button";
  import Icon from "$shared/ui/Icon";
  import SettingsGroup from "$shared/ui/SettingsGroup";
  import ComputerIcon from "@hugeicons/core-free-icons/ComputerIcon";
  import { onMount, tick } from "svelte";
  import AccountDialog from "../account/AccountDialog.svelte";

  /*
   * Your devices › rooms, on a computer that joined another: it can use the
   * rooms that computer keeps, by choice and after a plain question. Then it
   * says in words how its changes stand, and lists this computer's own
   * rooms, each shared by one action. Shown only on a computer that joined
   * another; the keeper itself never sees it.
   */
  let rooms = $state.raw<SyncRooms | null>(null);
  let asking = $state<"use" | "stop" | "share" | null>(null);
  /** The room a share is asked about: one that uses a sign-in set. */
  let askedRoom = $state.raw<SyncOwnRoom | null>(null);
  let answering = $state(false);
  let sharing = $state<string | null>(null);
  let refused = $state<{ id: string; text: string } | null>(null);
  let said = $state("");
  let useButton = $state<HTMLButtonElement>();
  let stopButton = $state<HTMLButtonElement>();
  const rowWords: Record<string, HTMLElement | undefined> = $state({});
  let disposed = false;
  let epoch = 0;
  /** While the keeper's rooms show here, how often the words are read again. */
  const READ_EVERY_MS = 5000;

  const name = $derived(deviceName(rooms?.keeper, m.sync_other_unnamed()));
  // Another computer says it keeps the rooms; this one never moves by itself.
  const claim = $derived(
    !rooms?.claimed
      ? ""
      : rooms.claimed_by
        ? m.sync_rooms_claimed({
            name: deviceName(rooms.claimed_by, m.sync_other_unnamed()),
            keeper: name,
          })
        : m.sync_rooms_claimed_unnamed({ keeper: name }),
  );

  async function read() {
    const at = ++epoch;
    try {
      const next = await commands.syncRooms();
      if (disposed || at !== epoch) return;
      tell(rooms, next);
      rooms = next;
    } catch {
      // The last known answer stands.
    }
  }

  /** Says, once, how a share that waited ended. */
  function tell(before: SyncRooms | null, after: SyncRooms) {
    if (!before?.on || !after.on) return;
    const keeper = deviceName(after.keeper, m.sync_other_unnamed());
    for (const room of before.own) {
      if (room.share !== "waiting") continue;
      const now = after.own.find((held) => held.id === room.id);
      if (!now || now.share === "shared")
        said = m.sync_rooms_shared({ room: room.name, name: keeper });
      else if (now.share === "declined")
        said = `${room.name}: ${m.sync_rooms_share_declined({ name: keeper })}`;
    }
  }

  onMount(() => {
    void read();
    const reread = () => void read();
    const timer = setInterval(() => {
      if (rooms?.on) void read();
    }, READ_EVERY_MS);
    window.addEventListener("focus", reread);
    return () => {
      disposed = true;
      clearInterval(timer);
      window.removeEventListener("focus", reread);
    };
  });

  async function setOn(on: boolean) {
    if (answering) return;
    answering = true;
    ++epoch;
    try {
      rooms = await commands.syncRoomsUse(on);
    } catch {
      await read();
    } finally {
      answering = false;
    }
    asking = null;
    await tick();
    // The button that opened the question is gone: focus goes to the one
    // that takes it back.
    (rooms?.on ? stopButton : useButton)?.focus();
  }

  /**
   * Shares at once, but for a room that uses a sign-in set: its sign-ins
   * never go, so that is said first and the person chooses.
   */
  function askToShare(room: SyncOwnRoom) {
    if (sharing) return;
    if (!room.sign_ins) {
      void share(room);
      return;
    }
    askedRoom = room;
    asking = "share";
  }

  async function confirmShare() {
    const room = askedRoom;
    asking = null;
    askedRoom = null;
    if (room) await share(room);
  }

  async function share(room: SyncOwnRoom) {
    if (sharing) return;
    sharing = room.id;
    refused = null;
    ++epoch;
    const answer = await commands
      .syncRoomsShare(room.id)
      .catch(() => ({ kind: "refused", reason: "failed" }) as const);
    sharing = null;
    if (answer.kind === "sent") {
      rooms = answer.rooms;
      said = m.sync_rooms_share_sent({ room: room.name, name });
      await tick();
      rowWords[room.id]?.focus();
      return;
    }
    refused = {
      id: room.id,
      text:
        answer.reason === "full"
          ? m.sync_rooms_share_full({ room: room.name, name })
          : m.sync_rooms_share_failed({ room: room.name }),
    };
    if (answer.reason !== "failed") await read();
  }

  /** How the changes made here stand, in words. */
  function standing(state: SyncRooms): string {
    const count = state.pending;
    switch (state.reach) {
      case "unreachable":
        if (count === 0) return m.sync_rooms_asleep_none({ name });
        if (count === 1) return m.sync_rooms_asleep_one({ name });
        return m.sync_rooms_asleep({ name, count: String(count) });
      case "refused":
        return m.sync_rooms_refused({ name });
      case "sync_off":
        return m.sync_rooms_sync_off({ name });
      case "too_old":
        return m.sync_rooms_too_old({ name });
      case "failed":
        return m.sync_rooms_failed({ name });
      case "ok":
        if (count === 0) return m.sync_rooms_on({ name });
        if (count === 1) return m.sync_rooms_sending_one({ name });
        return m.sync_rooms_sending({ name, count: String(count) });
      default:
        return m.sync_rooms_first({ name });
    }
  }

  function shareWords(room: SyncOwnRoom): string | null {
    if (room.share === "waiting") return m.sync_rooms_share_waiting({ name });
    if (room.share === "declined") return m.sync_rooms_share_declined({ name });
    if (room.share === "shared") return m.sync_rooms_share_kept();
    return null;
  }

  const pages = (count: number) =>
    count === 1 ? m.sync_rooms_pages_one() : m.sync_rooms_pages({ count: String(count) });

  const useBody = (count: number) =>
    count === 1
      ? m.sync_rooms_use_body_one({ name })
      : m.sync_rooms_use_body({ name, count: String(count) });

  /** Phones linked here show what this computer shows: the keeper's rooms too. */
  const phonesLine = (count: number) =>
    count === 1
      ? m.sync_rooms_use_phones_one({ name })
      : m.sync_rooms_use_phones({ name, count: String(count) });

  const onlyHere = (count: number) =>
    count === 1
      ? m.sync_rooms_only_here_one({ name })
      : m.sync_rooms_only_here({ name, count: String(count) });

  /** With no room of its own left, the keeper's rooms stay here as its own. */
  const noneOwn = $derived(!!rooms?.on && rooms.own.length === 0);

  const waitingLine = (count: number) => {
    if (noneOwn)
      return count === 1
        ? m.sync_rooms_stop_none_waiting_one({ name })
        : m.sync_rooms_stop_none_waiting({ name, count: String(count) });
    return count === 1
      ? m.sync_rooms_stop_waiting_one({ name })
      : m.sync_rooms_stop_waiting({ name, count: String(count) });
  };

  const dialogTitle = $derived(
    asking === "stop"
      ? m.sync_rooms_stop_title({ name })
      : asking === "share" && askedRoom
        ? m.sync_rooms_share_title({ room: askedRoom.name, name })
        : m.sync_rooms_use_title({ name }),
  );

  const dialogBody = $derived.by(() => {
    if (asking === "stop")
      return noneOwn ? m.sync_rooms_stop_body_none({ name }) : m.sync_rooms_stop_body({ name });
    if (asking === "share" && askedRoom)
      return m.sync_rooms_share_sign_ins({
        room: askedRoom.name,
        set: askedRoom.sign_ins ?? "",
        name,
      });
    return useBody(rooms?.own.length ?? 0);
  });
</script>

{#if rooms?.offered}
  <SettingsGroup title={m.sync_rooms_title()}>
    <div class="rooms-row">
      <span class="tile" aria-hidden="true">
        <Icon icon={ComputerIcon} size={17} strokeWidth={1.5} />
      </span>
      <p class="copy" aria-live="polite">
        {rooms.on ? standing(rooms) : m.sync_rooms_off({ name })}
      </p>
      {#if rooms.on}
        <Button
          size="compact"
          variant="ghost"
          bind:ref={stopButton}
          onclick={() => (asking = "stop")}
        >
          {m.sync_rooms_stop({ name })}
        </Button>
      {:else}
        <Button
          size="compact"
          variant="primary"
          bind:ref={useButton}
          onclick={() => (asking = "use")}
        >
          {m.sync_rooms_use({ name })}
        </Button>
      {/if}
    </div>
    <p class="claimed" role="status">{claim}</p>
    {#if rooms.on && rooms.pages_only_here > 0}
      <p class="only-here">{onlyHere(rooms.pages_only_here)}</p>
    {/if}
  </SettingsGroup>

  {#if rooms.on && rooms.own.length > 0}
    <SettingsGroup title={m.sync_rooms_own_title()} description={m.sync_rooms_own_note({ name })}>
      <ul class="own" aria-label={m.sync_rooms_own_title()}>
        {#each rooms.own as room (room.id)}
          {const words = $derived(shareWords(room))}
          <li class="rooms-row">
            <div class="copy">
              <h3>{room.name}</h3>
              <p tabindex="-1" bind:this={rowWords[room.id]}>
                {pages(room.pages)}{#if words}. {words}{/if}
              </p>
              {#if refused?.id === room.id}<p class="error" role="alert">{refused.text}</p>{/if}
            </div>
            {#if room.share !== "waiting" && room.share !== "shared"}
              <Button
                size="compact"
                variant="ghost"
                aria-label={m.sync_rooms_share_label({ room: room.name, name })}
                pending={sharing === room.id}
                disabled={!!sharing}
                onclick={() => askToShare(room)}
              >
                {m.sync_rooms_share()}
              </Button>
            {/if}
          </li>
        {/each}
      </ul>
    </SettingsGroup>
  {/if}
  <p class="sr-only" aria-live="polite">{said}</p>

  <AccountDialog
    bind:open={
      () => asking !== null,
      (open) => {
        if (!open && !answering) {
          asking = null;
          askedRoom = null;
        }
      }
    }
    title={dialogTitle}
    description={dialogBody}
  >
    <form
      onsubmit={(event) => {
        event.preventDefault();
        if (asking === "share") void confirmShare();
        else void setOn(asking === "use");
      }}
    >
      {#if asking === "use"}
        <p class="more">{m.sync_rooms_use_more({ name })}</p>
        {#if rooms.phones > 0}<p class="more">{phonesLine(rooms.phones)}</p>{/if}
      {:else if asking === "stop"}
        {#if rooms.pending > 0}<p class="more">{waitingLine(rooms.pending)}</p>{/if}
        {#if rooms.pages_only_here > 0 && !noneOwn}
          <p class="more">{m.sync_rooms_stop_pages_here()}</p>
        {/if}
      {/if}
      <footer>
        <Button
          disabled={answering}
          onclick={() => {
            asking = null;
            askedRoom = null;
          }}
        >
          {m.sync_computer_cancel()}
        </Button>
        <Button type="submit" variant="primary" pending={answering}>
          {asking === "stop"
            ? m.sync_rooms_stop_confirm()
            : asking === "share"
              ? m.sync_rooms_share()
              : m.sync_rooms_use_confirm({ name })}
        </Button>
      </footer>
    </form>
  </AccountDialog>
{/if}

<style>
  .own {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .rooms-row {
    position: relative;
    display: flex;
    align-items: center;
    gap: 12px;
    box-sizing: border-box;
    min-height: var(--row-page);
    padding: 12px 18px 12px 14px;
  }

  .rooms-row + .rooms-row::before {
    content: "";
    position: absolute;
    inset-inline: 14px 0;
    top: 0;
    height: 1px;
    background: var(--color-border);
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

  .copy {
    flex: 1;
    min-width: 0;
    margin: 0;
    color: var(--color-text);
    font-size: var(--text-body);
    line-height: 1.5;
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

  .copy p:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: 2px;
  }

  .copy .error {
    color: var(--color-danger);
  }

  .claimed {
    margin: 0;
    color: var(--color-text);
    font-size: var(--text-label);
    line-height: 1.5;
  }

  .claimed:not(:empty) {
    padding: 0 18px 12px 58px;
  }

  .only-here {
    margin: 0;
    padding: 0 18px 12px 58px;
    color: var(--color-muted);
    font-size: var(--text-label);
    line-height: 1.5;
  }

  .more {
    margin: 0 0 16px;
    color: var(--color-text);
    font-size: var(--text-body);
    line-height: 1.5;
  }

  .sr-only {
    position: absolute;
    width: 1px;
    height: 1px;
    margin: -1px;
    padding: 0;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
    border: 0;
  }
</style>
