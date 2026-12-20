<script lang="ts">
  import type { MobileController } from "../controller.svelte";
  import { copy } from "../copy";
  import type { SpaceIcon, SpaceLook } from "../ipc";
  import { hueOf } from "../model/spaces";
  import LookPicker from "./LookPicker.svelte";
  import Sheet from "./Sheet.svelte";
  import SpaceMark from "./SpaceMark.svelte";

  let { app, wide }: { app: MobileController; wide: boolean } = $props();

  const uid = $props.id();
  const space = $derived(
    app.editing === null
      ? null
      : (app.library.spaces.find((each) => each.id === app.editing) ?? null),
  );
  const index = $derived(space ? app.library.spaces.indexOf(space) : -1);
  // svelte-ignore state_referenced_locally
  let name = $state(space?.name ?? "");
  // svelte-ignore state_referenced_locally
  let color = $state(space ? hueOf(space.look) : 0);
  // svelte-ignore state_referenced_locally
  let icon = $state<SpaceIcon | null>(space?.look.icon ?? null);
  let saving = $state(false);
  const look = $derived<SpaceLook>({ ...(space?.look ?? {}), icon, color });
  const blank = $derived(name.trim() === "");

  async function save() {
    if (blank || saving) return;
    saving = true;
    try {
      await app.saveSpace(name.trim(), look);
    } finally {
      saving = false;
    }
  }
</script>

<Sheet title={space ? copy.editSpaceTitle : copy.newSpaceTitle} {wide} onclose={() => app.close()}>
  <form
    class="space"
    id={`${uid}-form`}
    onsubmit={(event) => {
      event.preventDefault();
      void save();
    }}
  >
    <div class="preview" aria-hidden="true">
      <SpaceMark space={{ name: name || "?", look }} size={28} />
    </div>
    <label class="field">
      <span>{copy.spaceName}</span>
      <input
        bind:value={name}
        type="text"
        maxlength="48"
        autocomplete="off"
        autocapitalize="words"
        enterkeyhint="done"
        data-autofocus={space ? undefined : ""}
        aria-invalid={blank}
      />
    </label>

    <LookPicker bind:color bind:icon />

    {#if space}
      <div class="manage">
        <button
          type="button"
          class="plain"
          disabled={index <= 0}
          onclick={() => void app.moveSpace(space.id, false)}>{copy.moveEarlier}</button
        >
        <button
          type="button"
          class="plain"
          disabled={index >= app.library.spaces.length - 1}
          onclick={() => void app.moveSpace(space.id, true)}>{copy.moveLater}</button
        >
        <button type="button" class="plain danger" onclick={() => void app.deleteSpace(space.id)}
          >{copy.deleteSpaceAsk}</button
        >
      </div>
    {/if}
  </form>

  {#snippet footer()}
    <button type="button" class="action" onclick={() => app.close()}>{copy.cancel}</button>
    <button type="submit" form={`${uid}-form`} class="action primary" disabled={blank || saving}
      >{space ? copy.save : copy.create}</button
    >
  {/snippet}
</Sheet>

<style>
  .space {
    display: grid;
    gap: 18px;
    padding: 4px 20px 24px;
  }

  .preview {
    display: grid;
    place-items: center;
    width: 3.5rem;
    height: 3.5rem;
    margin: 0 auto;
    border-radius: var(--radius-card);
    background: var(--color-fill);
  }

  .field {
    display: grid;
    gap: 6px;
    color: var(--color-muted);
    font-size: 0.8125rem;
    font-weight: 600;
  }

  .field input {
    box-sizing: border-box;
    width: 100%;
    min-height: 44px;
    padding: 0 12px;
    border: 0;
    border-radius: var(--radius-control);
    background: var(--color-field);
    color: var(--color-text);
    font-size: 1rem;
    font-weight: 450;
  }

  .field input:focus-visible {
    outline: none;
    box-shadow: var(--shadow-field-focus);
  }

  .manage {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .plain {
    min-height: 44px;
    padding: 0 14px;
    border: 0;
    border-radius: var(--radius-control);
    background: var(--color-fill);
    color: var(--color-text);
    font-weight: 600;
  }

  .plain:disabled {
    color: var(--color-faint);
  }

  .plain.danger {
    color: var(--color-danger);
  }

  .action {
    flex: 1;
    min-height: 44px;
    padding: 0 14px;
    border: 0;
    border-radius: var(--radius-control-large);
    background: var(--color-control);
    color: var(--color-on-control);
    font-weight: 600;
    box-shadow: var(--shadow-control);
  }

  .action.primary {
    background: var(--color-lit);
    color: var(--color-on-lit);
  }

  .action:disabled {
    opacity: 0.5;
  }
</style>
