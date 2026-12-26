<script lang="ts">
  import { onDestroy, tick, untrack } from "svelte";
  import { commands, type SyncCodeNew } from "$shared/ipc/bindings";
  import * as m from "$shared/i18n/messages";
  import Button from "$shared/ui/Button";
  import AccountDialog from "../account/AccountDialog.svelte";
  import { refusalWordsOnFirst } from "../../lib/recovery-code";
  import CodeField from "./CodeField.svelte";

  let {
    open = $bindable(false),
    held,
    onmade,
  }: {
    open?: boolean;
    /** This computer still holds the code of now: it need not be typed. */
    held: boolean;
    /** The new code waits to be saved: show it. */
    onmade: () => void;
  } = $props();

  let ask = $state(false);
  let typed = $state("");
  let making = $state(false);
  let error = $state<string | null>(null);
  let field = $state<CodeField | undefined>();

  $effect(() => {
    if (open) untrack(() => (ask = !held));
    else untrack(forget);
  });

  onDestroy(forget);

  function forget() {
    typed = "";
    error = null;
  }

  async function make() {
    if (making || (ask && !typed.trim())) return;
    making = true;
    error = null;
    const result = await commands
      .syncCodeNew(ask ? typed : null)
      .catch((): SyncCodeNew => ({ kind: "failed" }));
    making = false;
    if (result.kind === "done") {
      open = false;
      onmade();
      return;
    }
    if (result.kind === "failed") error = m.sync_recovery_new_failed();
    else if (!ask && result.reason === "wrong") {
      // The code it should hold is gone from the Keychain: the person's copy is left.
      ask = true;
      error = m.sync_recovery_type_it();
    } else error = refusalWordsOnFirst(result.reason);
    await tick();
    field?.focus();
  }
</script>

<AccountDialog
  bind:open={
    () => open,
    (next) => {
      if (next || !making) open = next;
    }
  }
  title={m.sync_recovery_new_title()}
  description={m.sync_recovery_new_body()}
  width={520}
>
  <form
    onsubmit={(event) => {
      event.preventDefault();
      void make();
    }}
  >
    {#if ask}
      <CodeField
        bind:this={field}
        bind:value={typed}
        bind:error
        label={m.sync_recovery_field_now()}
      />
    {:else}
      <p class="error" role="alert">{error ?? ""}</p>
    {/if}
    <footer>
      <Button disabled={making} onclick={() => (open = false)}>{m.sync_computer_cancel()}</Button>
      <Button type="submit" variant="primary" pending={making} disabled={ask && !typed.trim()}>
        {m.sync_recovery_new()}
      </Button>
    </footer>
  </form>
</AccountDialog>

<style>
  .error {
    margin: 0;
    color: var(--color-danger);
    font-size: var(--text-body);
    line-height: 1.5;
  }
</style>
