<script lang="ts">
  import { tick } from "svelte";
  import { commands, type SyncComputer, type SyncNameRefusal } from "$shared/ipc/bindings";
  import * as m from "$shared/i18n/messages";
  import Button from "$shared/ui/Button";
  import Field from "$shared/ui/Field";
  import LiveText from "$shared/ui/LiveText";
  import SettingsRow from "$shared/ui/SettingsRow";

  let {
    computer,
    onrenamed,
  }: {
    computer: SyncComputer;
    /** The name was kept: the page shows it from now on. */
    onrenamed: (computer: SyncComputer) => void;
  } = $props();

  // Shown → editing → shown again, with the result said in the status line.
  let editing = $state(false);
  let draft = $state("");
  let saving = $state(false);
  let refused = $state<SyncNameRefusal | null>(null);
  let said = $state<{ text: string; at: number } | null>(null);
  let renameButton = $state<HTMLButtonElement | undefined>();
  let form = $state<HTMLFormElement | undefined>();

  // The rules live in Rust (zephium_sync::identity::chosen_name); these are
  // only their words.
  const problems: Record<SyncNameRefusal, () => string> = {
    empty: m.sync_computer_name_empty,
    too_long: m.sync_computer_name_too_long,
    hidden: m.sync_computer_name_hidden,
    unavailable: m.sync_computer_rename_failed,
    failed: m.sync_computer_rename_failed,
  };
  const problem = $derived(refused ? problems[refused]() : undefined);

  function say(text: string) {
    said = { text, at: (said?.at ?? 0) + 1 };
  }

  async function edit() {
    draft = computer.name;
    refused = null;
    said = null;
    editing = true;
    await tick();
    const input = form?.querySelector("input");
    input?.focus();
    input?.select();
  }

  async function close() {
    editing = false;
    refused = null;
    await tick();
    renameButton?.focus();
  }

  async function save() {
    if (saving) return;
    saving = true;
    try {
      const result = await commands.syncSetName(draft);
      if (result.kind === "refused") {
        refused = result.reason;
        say(problems[result.reason]());
        return;
      }
      onrenamed(result.computer);
      await close();
      say(m.sync_computer_renamed({ name: result.computer.name }));
    } catch {
      refused = "failed";
      say(problems.failed());
    } finally {
      saving = false;
    }
  }
</script>

<SettingsRow
  settingId="sync.computer-name"
  title={m.sync_computer_name()}
  description={editing ? undefined : computer.name}
>
  {#if editing}
    <form
      class="rename"
      bind:this={form}
      onsubmit={(event) => {
        event.preventDefault();
        void save();
      }}
    >
      <Field
        label={m.sync_computer_name_field()}
        labelHidden
        bind:value={draft}
        autocomplete="off"
        spellcheck="false"
        error={problem}
        oninput={() => (refused = null)}
        onkeydown={(event) => {
          if (event.key !== "Escape") return;
          // Escape leaves the name as it was; it closes no dialog around it.
          event.preventDefault();
          event.stopPropagation();
          void close();
        }}
      />
      <div class="buttons">
        <Button size="compact" variant="ghost" disabled={saving} onclick={() => void close()}>
          {m.sync_computer_cancel()}
        </Button>
        <Button size="compact" type="submit" variant="primary" pending={saving}>
          {m.sync_computer_save()}
        </Button>
      </div>
    </form>
  {:else}
    <Button
      size="compact"
      variant="ghost"
      bind:ref={renameButton}
      aria-label={m.sync_computer_rename_label()}
      onclick={() => void edit()}
    >
      {m.sync_computer_rename()}
    </Button>
  {/if}
</SettingsRow>
<p class="sr-only" role="status">
  {#if said}{#key said.at}<LiveText text={said.text} />{/key}{/if}
</p>

<style>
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

  .rename {
    display: grid;
    gap: 8px;
    min-width: 220px;
  }

  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
</style>
