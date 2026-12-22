<script lang="ts">
  import { ShieldKeyIcon } from "@hugeicons/core-free-icons";
  import * as m from "$shared/i18n/messages";
  import { tabs } from "$domain/tabs";
  import Button from "$shared/ui/Button";
  import Icon from "$shared/ui/Icon";

  /*
   * In a strict room the site panel says so, with one way out: turning
   * strict off for this room. It sends the room's own choice (Off), never
   * the app setting, and nothing reloads: the page's next navigation follows.
   */
  const uid = $props.id();
  const space = $derived(tabs.protectionAvailable() ? tabs.activeSpace() : undefined);
  const strict = $derived(space?.protection.find((row) => row.option === "strict")?.on === true);

  // The room the person just turned strict off in: the row stays, saying so,
  // and focus moves to that line when the button goes, so it is read out.
  let turnedOff = $state<string | null>(null);
  let failed = $state(false);
  let busy = $state(false);
  let done = $state<HTMLElement | null>(null);

  $effect(() => {
    if (turnedOff !== null && turnedOff !== space?.id) turnedOff = null;
  });

  async function turnOff() {
    const id = space?.id;
    if (!id || busy) return;
    busy = true;
    failed = false;
    try {
      const { outcome } = await tabs.setSpaceProtection(id, "strict", "off");
      if (outcome === "applied" || outcome === "no_op") {
        turnedOff = id;
        queueMicrotask(() => done?.focus());
      } else failed = true;
    } catch {
      failed = true;
    } finally {
      busy = false;
    }
  }
</script>

{#if strict || (space && turnedOff === space.id)}
  <div class="strict" role="group" aria-labelledby={`${uid}-name`}>
    <div class="head">
      <span class="ui-menu-icon" aria-hidden="true"><Icon icon={ShieldKeyIcon} size={16} /></span>
      <span id={`${uid}-name`} class="name">{m.site_info_strict_room()}</span>
    </div>
    {#if strict}
      <p id={`${uid}-help`} class="help">{m.site_info_strict_room_help()}</p>
      <div class="action">
        <Button
          size="compact"
          variant="secondary"
          aria-busy={busy || undefined}
          aria-describedby={`${uid}-help`}
          onclick={turnOff}
        >
          {m.site_info_strict_turn_off()}
        </Button>
      </div>
    {:else}
      <p class="help" tabindex="-1" bind:this={done}>{m.site_info_strict_turned_off()}</p>
    {/if}
    {#if failed}<p class="error" role="alert">{m.room_privacy_failed()}</p>{/if}
  </div>
{/if}

<style>
  .strict {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding-block: 4px;
    padding-inline: var(--menu-item-inset);
  }

  .head {
    display: flex;
    align-items: center;
    gap: 10px;
    min-block-size: var(--menu-row);
  }

  .name {
    color: var(--color-text);
    font-size: var(--text-body);
    font-weight: 550;
  }

  .help {
    color: var(--color-muted);
    font-size: var(--text-caption);
    line-height: 1.45;
  }

  .help:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: 2px;
  }

  .action {
    display: flex;
    padding-block: 2px;
  }

  .error {
    color: var(--color-danger);
    font-size: var(--text-label);
  }
</style>
