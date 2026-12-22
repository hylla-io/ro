<script lang="ts">
  import * as m from "$shared/i18n/messages";
  import type {
    ProtectionChoiceView,
    ProtectionOptionView,
    RoomProtectionRowView,
  } from "$shared/ipc/bindings";
  import { tabs } from "$domain/tabs";
  import Button from "$shared/ui/Button";
  import Switch from "$shared/ui/Switch";

  let {
    space,
    rows,
    pages,
    sharing = [],
    linked = false,
    asking = $bindable(false),
  }: {
    /** The room's id. */
    space: string;
    /** What native holds for the room, one row per option. */
    rows: RoomProtectionRowView[];
    /** Tabs in the room: with none, there is nothing to reload. */
    pages: number;
    /** The names of the other rooms on the same sign-ins: they forget with it. */
    sharing?: string[];
    /** The profile syncs with linked devices, which take the choice too. */
    linked?: boolean;
    /** The question before forget on quit turns on is open. The editor
     *  around it closes it on Escape. */
    asking?: boolean;
  } = $props();

  const uid = $props.id();
  // Shown on a row strict turns on: it has no other choice to offer.
  const FORCED = "strict";
  const reasonId = `${uid}-strict-reason`;

  const names: Record<ProtectionOptionView, () => string> = {
    round_page_size: m.room_privacy_round_page_size,
    strict: m.room_privacy_strict,
    tracking_codes: m.room_privacy_tracking_codes,
    cookie_banners: m.room_privacy_cookie_banners,
    https_warning: m.room_privacy_https_warning,
    forget_on_quit: m.room_privacy_forget_on_quit,
  };

  // Forget on quit is a switch of its own: it asks first, and applies as ro
  // quits, not as pages load. The rest are pickers.
  const FORGET: ProtectionOptionView = "forget_on_quit";
  const pickers = $derived(rows.filter((row) => row.option !== FORGET));
  const forget = $derived(rows.find((row) => row.option === FORGET));
  // On by another room on the same sign-ins, not by this one's choice.
  const forgetShared = $derived(!!forget && forget.on && forget.choice !== "on");
  let forgetNote = $state("");
  let forgetBox = $state<HTMLElement>();
  let cancelButton = $state<HTMLButtonElement>();
  let wasAsking = false;

  $effect(() => {
    if (asking) {
      wasAsking = true;
      queueMicrotask(() => cancelButton?.focus());
    } else if (wasAsking) {
      // Closed here or by the editor's Escape: back to the switch.
      wasAsking = false;
      queueMicrotask(() => forgetBox?.querySelector<HTMLElement>('[role="switch"]')?.focus());
    }
  });

  async function setForget(on: boolean) {
    failed = false;
    try {
      const { outcome } = await tabs.setSpaceProtection(space, FORGET, on ? "on" : "inherit");
      if (outcome === "applied") {
        forgetNote = on ? m.room_privacy_forget_turned_on() : m.room_privacy_forget_turned_off();
      } else if (outcome !== "no_op") failed = true;
    } catch {
      failed = true;
    }
  }

  function flipForget(on: boolean) {
    if (on) asking = true;
    else void setForget(false);
  }

  function confirmForget() {
    asking = false;
    void setForget(true);
  }

  let changed = $state(false);
  let failed = $state(false);
  let reloading = $state(false);

  const anyForced = $derived(pickers.some((row) => row.forced_by_strict));
  const shown = (row: RoomProtectionRowView) => (row.forced_by_strict ? FORCED : row.choice);
  const current = (option: ProtectionOptionView) => {
    const row = rows.find((entry) => entry.option === option);
    return row ? shown(row) : "";
  };

  async function choose(option: ProtectionOptionView, select: HTMLSelectElement) {
    const choice = select.value as ProtectionChoiceView;
    failed = false;
    try {
      const { outcome } = await tabs.setSpaceProtection(space, option, choice);
      if (outcome === "applied") changed = true;
      else if (outcome !== "no_op") failed = true;
    } catch {
      failed = true;
    }
    // The picker shows what native holds, so a refused choice goes back.
    select.value = current(option);
  }

  async function reload() {
    if (reloading) return;
    reloading = true;
    failed = false;
    try {
      const { outcome } = await tabs.reloadSpacePages(space);
      if (outcome === "rejected" || outcome === "failed") failed = true;
      else changed = false;
    } catch {
      failed = true;
    } finally {
      reloading = false;
    }
  }
</script>

<div class="group" role="group" aria-labelledby={`${uid}-privacy`}>
  <span id={`${uid}-privacy`} class="group-head">{m.room_privacy_label()}</span>
  {#each pickers as row (row.option)}
    <div class="row">
      <label class="row-name" for={`${uid}-${row.option}`}>{names[row.option]()}</label>
      <select
        id={`${uid}-${row.option}`}
        class="row-select"
        value={shown(row)}
        disabled={row.forced_by_strict}
        aria-describedby={row.forced_by_strict ? reasonId : undefined}
        onchange={(event) => void choose(row.option, event.currentTarget)}
      >
        {#if row.forced_by_strict}
          <option value={FORCED}>{m.room_privacy_on_strict()}</option>
        {:else}
          <option value="inherit">
            {row.app_default ? m.room_privacy_app_on() : m.room_privacy_app_off()}
          </option>
          <option value="on">{m.room_privacy_on()}</option>
          <option value="off">{m.room_privacy_off()}</option>
        {/if}
      </select>
    </div>
  {/each}
  {#if anyForced}<p id={reasonId} class="group-help">{m.room_privacy_strict_reason()}</p>{/if}
  {#if forget}
    <div class="forget" bind:this={forgetBox}>
      <Switch
        label={m.room_privacy_forget_on_quit()}
        description={forgetShared ? m.room_privacy_forget_shared() : m.room_privacy_forget_help()}
        checked={forget.choice === "on"}
        disabled={asking}
        onchange={flipForget}
      />
    </div>
    {#if asking}
      <div
        class="confirm"
        role="alertdialog"
        aria-labelledby={`${uid}-forget-title`}
        aria-describedby={`${uid}-forget-body`}
      >
        <p id={`${uid}-forget-title`} class="confirm-title">{m.room_privacy_forget_ask_title()}</p>
        <div id={`${uid}-forget-body`}>
          <p class="group-help">{m.room_privacy_forget_ask_body()}</p>
          {#if sharing.length}
            <p class="group-help">
              {m.room_privacy_forget_ask_shared({ rooms: sharing.join(", ") })}
            </p>
          {/if}
          <p class="group-help">{m.room_privacy_forget_ask_tabs()}</p>
          {#if linked}<p class="group-help">{m.room_privacy_forget_ask_devices()}</p>{/if}
        </div>
        <div class="confirm-actions">
          <Button
            size="compact"
            variant="secondary"
            bind:ref={cancelButton}
            onclick={() => (asking = false)}
          >
            {m.space_cancel()}
          </Button>
          <Button size="compact" variant="primary" onclick={confirmForget}>
            {m.room_privacy_forget_confirm()}
          </Button>
        </div>
      </div>
    {/if}
    <p class="announce" role="status">{forgetNote}</p>
  {/if}
  <div class="applies" role="status">
    {#if changed}
      <p class="group-help">{m.room_privacy_applies()}</p>
      {#if pages > 0}
        <Button size="compact" variant="secondary" pending={reloading} onclick={reload}>
          {m.room_privacy_reload()}
        </Button>
      {/if}
    {/if}
  </div>
  {#if failed}<p class="row-error" role="alert">{m.room_privacy_failed()}</p>{/if}
</div>

<style>
  .group {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }

  .group-head {
    display: flex;
    align-items: center;
    min-height: 20px;
    padding-inline: 2px;
    color: var(--color-faint);
    font-size: var(--text-caption);
    font-weight: 550;
    letter-spacing: 0.01em;
  }

  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 4px 8px;
    min-width: 0;
  }

  .row-name {
    flex: 1 1 96px;
    min-width: 0;
    padding-inline: 2px;
    color: var(--color-text);
    font-size: var(--text-label);
  }

  .row-select {
    flex: 0 1 auto;
    min-width: 0;
    max-width: 100%;
    min-height: 32px;
    padding-inline: 8px;
    border: 0;
    border-radius: var(--radius-inset);
    background: var(--row-hover);
    box-shadow: var(--row-rim);
    color: var(--color-text);
    font: inherit;
    font-size: var(--text-body);
  }

  .row-select:focus-visible {
    box-shadow: var(--shadow-field-focus);
    outline: none;
  }

  .row-select:disabled {
    color: var(--color-muted);
  }

  .applies {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }

  .group-help {
    padding-inline: 2px;
    color: var(--color-muted);
    font-size: var(--text-caption);
    line-height: 1.45;
  }

  .forget {
    padding-inline: 2px;
  }

  .confirm {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 10px;
    border-radius: var(--radius-inset);
    background: var(--row-hover);
    box-shadow: var(--row-rim);
  }

  .confirm-title {
    color: var(--color-text);
    font-size: var(--text-label);
    font-weight: 600;
  }

  .confirm-actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 6px;
  }

  /* Read out, not shown: the switch itself shows the new state. */
  .announce {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  .row-error {
    color: var(--color-danger);
    font-size: var(--text-label);
  }
</style>
