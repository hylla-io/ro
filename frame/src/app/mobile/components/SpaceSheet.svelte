<script lang="ts">
  import { tick } from "svelte";
  import { ArrowDown01Icon } from "@hugeicons/core-free-icons";
  import Icon from "$shared/ui/Icon";
  import type { MobileController } from "../controller.svelte";
  import { copy } from "../copy";
  import type { RoomProtection, SpaceIcon, SpaceLook } from "../ipc";
  import { hueOf, loginSetsOf } from "../model/spaces";
  import LookPicker from "./LookPicker.svelte";
  import RoomPrivacy from "./RoomPrivacy.svelte";
  import RoomRunsOn from "./RoomRunsOn.svelte";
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
  /** The room's privacy picks, sent when it is saved. */
  // svelte-ignore state_referenced_locally
  let protection = $state<RoomProtection>({ ...(space?.protection ?? {}) });
  const look = $derived<SpaceLook>({ ...(space?.look ?? {}), icon, color });
  const blank = $derived(name.trim() === "");

  /* Sign-ins: offered only when the Mac takes sets. "" is Main. */
  const NEW_SET = "new";
  const offered = $derived(app.library.takesLogins === true);
  const sets = $derived(loginSetsOf(app.library));
  // svelte-ignore state_referenced_locally
  let login = $state(space?.login ?? "");
  /** "New sign-ins…" is picked: its name field shows. */
  let naming = $state(false);
  let setName = $state("");
  let adding = $state(false);
  let picker: HTMLSelectElement | undefined = $state();
  let nameField: HTMLInputElement | undefined = $state();

  async function picked(value: string) {
    if (value !== NEW_SET) {
      login = value;
      return;
    }
    naming = true;
    await tick();
    nameField?.focus();
  }

  /** Back to the set picked before, the focus on the picker. */
  async function stopNaming() {
    naming = false;
    setName = "";
    if (picker) picker.value = login;
    await tick();
    picker?.focus();
  }

  async function addSet() {
    if (!setName.trim() || adding) return;
    adding = true;
    try {
      const id = await app.createLoginSet(setName.trim());
      if (id === null) return;
      login = id;
      await stopNaming();
    } finally {
      adding = false;
    }
  }

  async function save() {
    if (blank || saving) return;
    saving = true;
    try {
      await app.saveSpace(name.trim(), look, offered ? login || null : undefined, protection);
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

    {#if offered}
      <div class="field">
        <label for={`${uid}-logins`}>{copy.signIns}</label>
        <div class="select">
          <select
            id={`${uid}-logins`}
            bind:this={picker}
            aria-describedby={`${uid}-logins-help`}
            onchange={(event) => void picked(event.currentTarget.value)}
          >
            <option value="" selected={!naming && login === ""}>{copy.signInsMain}</option>
            {#each sets as set (set.id)}
              <option value={set.id} selected={!naming && login === set.id}>{set.name}</option>
            {/each}
            <option value={NEW_SET} selected={naming}>{copy.signInsNew}</option>
          </select>
          <span class="chevron" aria-hidden="true"><Icon icon={ArrowDown01Icon} size={16} /></span>
        </div>
        <p class="help" id={`${uid}-logins-help`}>{copy.signInsHelp}</p>
      </div>
      {#if naming}
        <div class="new-set">
          <label class="field">
            <span>{copy.signInsName}</span>
            <input
              bind:this={nameField}
              bind:value={setName}
              type="text"
              maxlength="48"
              autocomplete="off"
              autocapitalize="words"
              enterkeyhint="done"
              onkeydown={(event) => {
                if (event.key === "Enter") {
                  event.preventDefault();
                  void addSet();
                } else if (event.key === "Escape") {
                  event.preventDefault();
                  event.stopPropagation();
                  void stopNaming();
                }
              }}
            />
          </label>
          <div class="manage">
            <button type="button" class="plain" onclick={() => void stopNaming()}>
              {copy.cancel}
            </button>
            <button
              type="button"
              class="plain"
              disabled={!setName.trim() || adding}
              onclick={() => void addSet()}
            >
              {copy.signInsAdd}
            </button>
          </div>
        </div>
      {/if}
    {/if}

    <RoomPrivacy {app} {space} bind:choices={protection} />

    {#if space?.runsOn}<RoomRunsOn runs={space.runsOn} />{/if}

    {#if space}
      <div class="manage">
        <button
          type="button"
          class="plain"
          disabled={index <= 0}
          onclick={() => void app.moveSpace(space.id, false)}
        >
          {copy.moveEarlier}
        </button>
        <button
          type="button"
          class="plain"
          disabled={index >= app.library.spaces.length - 1}
          onclick={() => void app.moveSpace(space.id, true)}
        >
          {copy.moveLater}
        </button>
        <button type="button" class="plain danger" onclick={() => void app.deleteSpace(space.id)}>
          {copy.deleteSpaceAsk}
        </button>
      </div>
    {/if}
  </form>

  {#snippet footer()}
    <button type="button" class="action" onclick={() => app.close()}>{copy.cancel}</button>
    <button type="submit" form={`${uid}-form`} class="action primary" disabled={blank || saving}>
      {space ? copy.save : copy.create}
    </button>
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

  .select {
    position: relative;
  }

  .chevron {
    position: absolute;
    inset-inline-end: 12px;
    top: 50%;
    display: flex;
    color: var(--color-muted);
    pointer-events: none;
    translate: 0 -50%;
  }

  .field select {
    box-sizing: border-box;
    width: 100%;
    min-height: 44px;
    padding: 0 40px 0 12px;
    appearance: none;
    border: 0;
    border-radius: var(--radius-control);
    background: var(--color-field);
    color: var(--color-text);
    font-size: 1rem;
    font-weight: 450;
  }

  .field select:focus-visible {
    outline: none;
    box-shadow: var(--shadow-field-focus);
  }

  .help {
    margin: 0;
    font-weight: 450;
  }

  .new-set {
    display: grid;
    gap: 8px;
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
