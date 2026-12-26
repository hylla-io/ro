<script lang="ts">
  import { onDestroy, tick, untrack } from "svelte";
  import { commands, type SyncCodeNew, type SyncCodeNext } from "$shared/ipc/bindings";
  import * as m from "$shared/i18n/messages";
  import Button from "$shared/ui/Button";
  import AccountDialog from "../account/AccountDialog.svelte";
  import { refusalWordsOnFirst } from "../../lib/recovery-code";
  import CodeField from "./CodeField.svelte";
  import CodeGroups from "./CodeGroups.svelte";

  let {
    open = $bindable(false),
    held,
    onmade,
  }: {
    open?: boolean;
    /** This computer still holds the code of now: it need not be typed. */
    held: boolean;
    /** The code its person saved is the group's now. */
    onmade: () => void;
  } = $props();

  let ask = $state(false);
  let typed = $state("");
  let making = $state(false);
  let error = $state<string | null>(null);
  let field = $state<CodeField | undefined>();
  let heading = $state<HTMLElement | undefined>();
  // The code to come: nothing is signed until its person saved it.
  let next = $state.raw<{ id: string; groups: string[] } | null>(null);

  $effect(() => {
    if (open) untrack(() => (ask = !held));
    else untrack(forget);
  });

  onDestroy(forget);

  /** Without I saved it the code to come goes, here and in Rust. */
  function drop() {
    if (next) void commands.syncNextForget().catch(() => {});
    next = null;
  }

  function forget() {
    drop();
    typed = "";
    error = null;
  }

  /** Shows the code to come. Nothing is signed. */
  async function show() {
    if (making || (ask && !typed.trim())) return;
    making = true;
    error = null;
    const result = await commands
      .syncCodeNext(ask ? typed : null)
      .catch((): SyncCodeNext => ({ kind: "failed" }));
    making = false;
    if (result.kind !== "code") return refuse(result);
    next = { id: result.id, groups: result.groups };
    await tick();
    // Focus goes to the heading, so a screen reader reads what came.
    heading?.focus();
  }

  /** The person saved the code to come: now it is the group's. */
  async function make() {
    if (making || !next) return;
    making = true;
    error = null;
    const result = await commands
      .syncCodeNew(ask ? typed : null, next.id)
      .catch((): SyncCodeNew => ({ kind: "failed" }));
    making = false;
    if (result.kind === "refused") return refuse(result);
    if (result.kind === "failed") {
      error = m.sync_recovery_new_failed();
      return;
    }
    // Rust let go of the code; so does the page.
    next = null;
    open = false;
    onmade();
  }

  async function refuse(result: Exclude<SyncCodeNext, { kind: "code" }>) {
    drop();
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
  description={next ? undefined : m.sync_recovery_new_body()}
  width={520}
>
  {#if next}
    <h3 tabindex="-1" bind:this={heading}>{m.sync_recovery_next_heading()}</h3>
    <p>{m.sync_recovery_next_new()}</p>
    <CodeGroups groups={next.groups} next={next.id} />
    <p class="error" role="alert">{error ?? ""}</p>
    <footer>
      <Button disabled={making} onclick={() => (open = false)}>{m.sync_computer_cancel()}</Button>
      <Button variant="primary" pending={making} onclick={() => void make()}>
        {m.sync_recovery_saved()}
      </Button>
    </footer>
  {:else}
    <form
      onsubmit={(event) => {
        event.preventDefault();
        void show();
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
          {m.sync_move_continue()}
        </Button>
      </footer>
    </form>
  {/if}
</AccountDialog>

<style>
  h3 {
    margin: 14px 0 12px;
    color: var(--color-text);
    font-size: var(--text-page-title);
    font-weight: 600;
    line-height: 1.4;
  }

  h3:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: 2px;
    border-radius: var(--radius-control-compact);
  }

  p {
    margin: 0;
    font-size: var(--text-body);
    line-height: 1.5;
  }

  .error {
    color: var(--color-danger);
  }
</style>
