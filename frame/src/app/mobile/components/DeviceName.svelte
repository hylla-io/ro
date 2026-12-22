<script lang="ts">
  import { tick } from "svelte";
  import Button from "$shared/ui/Button";
  import LiveText from "$shared/ui/LiveText";
  import type { MobileController } from "../controller.svelte";
  import { copy } from "../copy";

  let { app }: { app: MobileController } = $props();

  const uid = $props.id();
  // What this device is, as the person reads it: an iPad, or else an iPhone.
  const kind = $derived(app.state.device === "iPad" ? "iPad" : "iPhone");
  const name = $derived(app.state.deviceName ?? app.state.device ?? kind);
  let editing = $state(false);
  let draft = $state("");
  let saving = $state(false);
  let problem = $state<string | null>(null);
  let said = $state<{ text: string; at: number } | null>(null);
  let input = $state<HTMLInputElement | undefined>();
  let renameButton = $state<HTMLButtonElement | undefined>();

  function say(text: string) {
    said = { text, at: (said?.at ?? 0) + 1 };
  }

  async function edit() {
    draft = name;
    problem = null;
    said = null;
    editing = true;
    await tick();
    input?.focus();
    input?.select();
  }

  async function close() {
    editing = false;
    problem = null;
    await tick();
    renameButton?.focus();
  }

  async function save() {
    if (saving) return;
    saving = true;
    try {
      const refused = await app.renameDevice(draft);
      if (refused) {
        problem = copy.deviceNameProblem[refused];
        say(problem);
        input?.focus();
        return;
      }
      await close();
      say(copy.deviceRenamed(kind, draft.trim()));
    } finally {
      saving = false;
    }
  }
</script>

<div class="row device-name">
  {#if editing}
    <form
      onsubmit={(event) => {
        event.preventDefault();
        void save();
      }}
    >
      <label class="field">
        <span>{copy.deviceNameLabel}</span>
        <input
          bind:this={input}
          bind:value={draft}
          type="text"
          autocomplete="off"
          autocapitalize="words"
          enterkeyhint="done"
          spellcheck="false"
          aria-invalid={problem ? true : undefined}
          aria-describedby={problem ? `${uid}-problem` : undefined}
          oninput={() => (problem = null)}
          onkeydown={(event) => {
            if (event.key !== "Escape") return;
            event.preventDefault();
            event.stopPropagation();
            void close();
          }}
        />
      </label>
      {#if problem}<p id={`${uid}-problem`} class="error">{problem}</p>{/if}
      <div class="buttons">
        <Button variant="ghost" disabled={saving} onclick={() => void close()}>
          {copy.cancel}
        </Button>
        <Button type="submit" variant="primary" pending={saving}>{copy.saveName}</Button>
      </div>
    </form>
  {:else}
    <div class="shown">
      <strong>{copy.thisDevice(kind)}</strong>
      <span class="name">{name}</span>
      <span class="help">{copy.deviceNameHelp}</span>
    </div>
    <Button
      variant="secondary"
      bind:ref={renameButton}
      aria-label={copy.renameDeviceLabel(kind)}
      onclick={() => void edit()}
    >
      {copy.renameDevice}
    </Button>
  {/if}
  <p class="sr-only" role="status">
    {#if said}{#key said.at}<LiveText text={said.text} />{/key}{/if}
  </p>
</div>

<style>
  .device-name {
    position: relative;
    padding: 12px 16px;
    display: flex;
    align-items: center;
    gap: 12px;
  }

  .shown {
    display: grid;
    flex: 1;
    gap: 2px;
    min-width: 0;
  }

  .shown strong {
    color: var(--color-text);
    font-size: 0.9375rem;
  }

  .name {
    overflow: hidden;
    color: var(--color-text);
    font-size: 0.9375rem;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .help {
    color: var(--color-muted);
    font-size: 0.875rem;
    line-height: 1.45;
  }

  form {
    display: grid;
    flex: 1;
    gap: 8px;
  }

  .field {
    display: grid;
    gap: 6px;
  }

  .field span {
    color: var(--color-muted);
    font-size: 0.875rem;
    font-weight: 600;
  }

  .field input {
    box-sizing: border-box;
    width: 100%;
    min-height: 44px;
    padding: 0 12px;
    border: 0;
    border-radius: var(--radius-control);
    outline: none;
    background: var(--color-field);
    color: var(--color-text);
    font-size: 0.9375rem;
  }

  .field input:focus {
    box-shadow: var(--shadow-field-focus);
  }

  .field input[aria-invalid="true"] {
    box-shadow: 0 0 0 2px var(--color-danger);
  }

  .error {
    margin: 0;
    color: var(--color-danger);
    font-size: 0.875rem;
  }

  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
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
