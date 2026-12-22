<script lang="ts">
  import * as m from "$shared/i18n/messages";
  import type {
    ProtectionChoiceView,
    ProtectionOptionView,
    RoomProtectionRowView,
  } from "$shared/ipc/bindings";
  import { tabs } from "$domain/tabs";
  import Button from "$shared/ui/Button";

  let {
    space,
    rows,
    pages,
  }: {
    /** The room's id. */
    space: string;
    /** What native holds for the room, one row per option. */
    rows: RoomProtectionRowView[];
    /** Tabs in the room: with none, there is nothing to reload. */
    pages: number;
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
  };

  let changed = $state(false);
  let failed = $state(false);
  let reloading = $state(false);

  const anyForced = $derived(rows.some((row) => row.forced_by_strict));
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
  {#each rows as row (row.option)}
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

  .row-error {
    color: var(--color-danger);
    font-size: var(--text-label);
  }
</style>
