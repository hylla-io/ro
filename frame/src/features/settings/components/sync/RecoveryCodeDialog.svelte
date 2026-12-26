<script lang="ts">
  import { onDestroy, tick, untrack } from "svelte";
  import { commands, type SyncCode, type SyncCodeCopy } from "$shared/ipc/bindings";
  import * as m from "$shared/i18n/messages";
  import Button from "$shared/ui/Button";
  import AccountDialog from "../account/AccountDialog.svelte";

  let { open = $bindable(false) }: { open?: boolean } = $props();

  // The code is the secret of the whole group: it is here only while it shows.
  let shown = $state.raw<SyncCode | null>(null);
  let copied = $state.raw<SyncCodeCopy | null>(null);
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
    copied = null;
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

  async function copy() {
    if (shown?.kind !== "code") return;
    const at = asked;
    copied = null;
    // Rust copies it: the page's own copy would go to other devices too.
    const done = await commands.syncCodeCopy().catch((): SyncCodeCopy => ({ kind: "failed" }));
    if (at === asked) copied = done;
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
    {@const total = shown.groups.length}
    <p class="words" tabindex="-1" bind:this={words}>{m.sync_recovery_body()}</p>
    <!-- Safari takes a list without markers for no list: the role says it is one. -->
    <ol class="groups" role="list" aria-label={m.sync_recovery_title()}>
      {#each shown.groups as group, at (at)}
        <li
          aria-label={m.sync_recovery_group({
            number: at + 1,
            total,
            characters: [...group].join(" "),
          })}
        >
          <span aria-hidden="true">{group}</span>
        </li>
      {/each}
    </ol>
    <div class="copy">
      <Button size="compact" onclick={() => void copy()}>{m.sync_recovery_copy()}</Button>
      <p role="status">
        {copied?.kind === "copied"
          ? m.sync_recovery_copied({ minutes: Math.round(copied.clears_in_secs / 60) })
          : copied
            ? m.sync_recovery_copy_failed()
            : ""}
      </p>
    </div>
    <p class="advice">{m.sync_recovery_advice()}</p>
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

  .groups {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(5rem, 1fr));
    gap: 10px 12px;
    margin: 18px 0 14px;
    padding: 0;
    color: var(--color-text);
    font-family: var(--font-mono);
    font-size: 1.5rem;
    font-weight: 600;
    line-height: 1.3;
    letter-spacing: 0.06em;
    list-style: none;

    /* A copy by hand would go to other devices: Copy does not. */
    /* stylelint-disable-next-line property-no-vendor-prefix */
    -webkit-user-select: none;
    user-select: none;
  }

  .copy {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .advice {
    margin-block-start: 12px;
    color: var(--color-muted);
  }

  .error {
    margin-block-start: 12px;
    color: var(--color-danger);
  }
</style>
