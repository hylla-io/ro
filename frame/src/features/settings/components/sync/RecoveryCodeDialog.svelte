<script lang="ts">
  import { onDestroy, tick, untrack } from "svelte";
  import { commands, type SyncCode } from "$shared/ipc/bindings";
  import * as m from "$shared/i18n/messages";
  import Button from "$shared/ui/Button";
  import AccountDialog from "../account/AccountDialog.svelte";
  import CodeGroups from "./CodeGroups.svelte";
  import StolenAdvice from "./StolenAdvice.svelte";

  let { open = $bindable(false) }: { open?: boolean } = $props();

  // The code is the secret of the whole group: it is here only while it shows.
  let shown = $state.raw<SyncCode | null>(null);
  let saving = $state(false);
  let saveFailed = $state(false);
  let words = $state<HTMLElement | undefined>();
  let asked = 0;

  $effect(() => {
    if (open) untrack(() => void load());
    else untrack(forget);
  });

  onDestroy(forget);

  function forget() {
    asked += 1;
    shown = null;
    saveFailed = false;
  }

  async function load() {
    forget();
    const at = asked;
    const next = await commands.syncCodeShow().catch((): SyncCode => ({ kind: "failed" }));
    // Closed while it asked: the code must not outlive the dialog.
    if (at !== asked) return;
    shown = next;
    await tick();
    // Focus goes to the words, so a screen reader reads what came.
    words?.focus();
  }

  async function saved() {
    if (saving) return;
    saving = true;
    saveFailed = false;
    const done = await commands.syncCodeSaved().catch(() => false);
    saving = false;
    if (done) open = false;
    else saveFailed = true;
  }
</script>

<AccountDialog
  bind:open={
    () => open,
    (next) => {
      if (next || !saving) open = next;
    }
  }
  title={m.sync_recovery_dialog_title()}
  width={520}
>
  {#if !shown}
    <p class="words" role="status">{m.sync_recovery_reading()}</p>
  {:else if shown.kind === "code"}
    <p class="words" tabindex="-1" bind:this={words}>{m.sync_recovery_body()}</p>
    <CodeGroups groups={shown.groups} />
    <StolenAdvice />
    {#if saveFailed}<p class="error" role="alert">{m.sync_recovery_saved_failed()}</p>{/if}
  {:else}
    <p class="words" role="alert" tabindex="-1" bind:this={words}>
      {shown.kind === "none" ? m.sync_recovery_none() : m.sync_recovery_failed()}
    </p>
  {/if}
  <footer>
    {#if shown?.kind === "none"}
      <Button variant="primary" onclick={() => (open = false)}>{m.sync_done()}</Button>
    {:else}
      <Button disabled={saving} onclick={() => (open = false)}>{m.sync_recovery_not_now()}</Button>
      {#if shown?.kind === "code"}
        <Button variant="primary" pending={saving} onclick={() => void saved()}>
          {m.sync_recovery_saved()}
        </Button>
      {:else if shown}
        <Button variant="primary" onclick={() => void load()}>{m.sync_recovery_retry()}</Button>
      {/if}
    {/if}
  </footer>
</AccountDialog>

<style>
  p {
    margin: 0;
    font-size: var(--text-body);
    line-height: 1.5;
  }

  .words {
    margin-block-start: 10px;
  }

  .words:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: 2px;
    border-radius: var(--radius-control-compact);
  }

  .error {
    margin-block-start: 12px;
    color: var(--color-danger);
  }
</style>
