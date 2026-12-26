<script lang="ts">
  import { onDestroy, tick, untrack } from "svelte";
  import { commands, type SyncSplitDone } from "$shared/ipc/bindings";
  import * as m from "$shared/i18n/messages";
  import Button from "$shared/ui/Button";
  import AccountDialog from "../account/AccountDialog.svelte";
  import { refusalWords } from "../../lib/recovery-code";
  import CodeField from "./CodeField.svelte";

  let {
    open = $bindable(false),
    title,
    text,
    onchosen,
  }: {
    open?: boolean;
    title: string;
    /** Which two computers say they are first, or what typing the code does. */
    text: string;
    /** The code is of one of them: what that did, in words. */
    onchosen: (said: string) => void;
  } = $props();

  const SAID = {
    switched: () => m.sync_split_switched(),
    kept: () => m.sync_split_kept(),
    looking: () => m.sync_looking_again(),
  };

  // The code opens the whole group: it goes with the dialog.
  let typed = $state("");
  let busy = $state(false);
  let error = $state<string | null>(null);
  let field = $state<CodeField | undefined>();

  $effect(() => {
    if (!open) untrack(forget);
  });

  onDestroy(forget);

  function forget() {
    typed = "";
    error = null;
  }

  async function choose() {
    if (busy || !typed.trim()) return;
    busy = true;
    error = null;
    const result = await commands
      .syncSplitChoose(typed)
      .catch((): SyncSplitDone => ({ kind: "failed" }));
    busy = false;
    if (result.kind !== "refused" && result.kind !== "failed") {
      open = false;
      onchosen(SAID[result.kind]());
      return;
    }
    error = result.kind === "refused" ? refusalWords(result.reason) : m.sync_move_check_failed();
    await tick();
    field?.focus();
  }
</script>

<AccountDialog
  bind:open={
    () => open,
    (next) => {
      if (next || !busy) open = next;
    }
  }
  {title}
  description={text}
  width={520}
>
  <form
    onsubmit={(event) => {
      event.preventDefault();
      void choose();
    }}
  >
    <CodeField
      bind:this={field}
      bind:value={typed}
      bind:error
      label={m.sync_recovery_field_now()}
    />
    <footer>
      <Button disabled={busy} onclick={() => (open = false)}>{m.sync_computer_cancel()}</Button>
      <Button type="submit" variant="primary" pending={busy} disabled={!typed.trim()}>
        {m.sync_move_continue()}
      </Button>
    </footer>
  </form>
</AccountDialog>
