<script lang="ts">
  import { tick } from "svelte";
  import Button from "$shared/ui/Button";
  import SettingsGroup from "$shared/ui/SettingsGroup";
  import type { MobileController } from "../controller.svelte";
  import { copy } from "../copy";
  import { loginSetsOf, spacesUsing } from "../model/spaces";

  let { app }: { app: MobileController } = $props();

  const uid = $props.id();
  const sets = $derived(loginSetsOf(app.library));
  /** The set whose name is being changed. */
  let renaming = $state<string | null>(null);
  let newName = $state("");
  let saving = $state(false);
  let list: HTMLElement | undefined = $state();

  /** The focus back on a row's Rename button, as the field leaves. */
  async function focusRename(id: string) {
    await tick();
    list?.querySelector<HTMLElement>(`[data-rename="${CSS.escape(id)}"]`)?.focus();
  }

  function startRename(id: string, name: string) {
    renaming = id;
    newName = name;
    void tick().then(() => list?.querySelector<HTMLInputElement>("[data-new-name]")?.focus());
  }

  async function stopRename(id: string) {
    renaming = null;
    await focusRename(id);
  }

  async function rename(id: string) {
    if (!newName.trim() || saving) return;
    saving = true;
    try {
      if (!(await app.renameLoginSet(id, newName.trim()))) return;
    } finally {
      saving = false;
    }
    await stopRename(id);
  }
</script>

{#if app.library.takesLogins}
  <SettingsGroup title={copy.signIns} description={copy.signInsSettingsHelp}>
    {#if sets.length}
      <ul class="sets" aria-label={copy.signIns} bind:this={list}>
        {#each sets as set (set.id)}
          {const using = $derived(spacesUsing(set, app.library))}
          <li class="row set">
            {#if renaming === set.id}
              <form
                class="rename"
                onsubmit={(event) => {
                  event.preventDefault();
                  void rename(set.id);
                }}
              >
                <label class="name">
                  <span>{copy.newName}</span>
                  <input
                    data-new-name
                    bind:value={newName}
                    type="text"
                    maxlength="48"
                    autocomplete="off"
                    autocapitalize="words"
                    enterkeyhint="done"
                    aria-invalid={newName.trim() === ""}
                    onkeydown={(event) => {
                      if (event.key === "Escape") {
                        event.preventDefault();
                        event.stopPropagation();
                        void stopRename(set.id);
                      }
                    }}
                  />
                </label>
                <div class="buttons">
                  <Button variant="ghost" onclick={() => void stopRename(set.id)}>
                    {copy.cancel}
                  </Button>
                  <Button
                    type="submit"
                    variant="primary"
                    pending={saving}
                    disabled={!newName.trim()}
                  >
                    {copy.save}
                  </Button>
                </div>
              </form>
            {:else}
              <span class="what">
                <strong>{set.name}</strong>
                <span id={`${uid}-${set.id}-use`}>
                  {using.length ? copy.signInsUsedBy(using) : copy.signInsUnused}
                </span>
              </span>
              <div class="buttons">
                <Button
                  variant="secondary"
                  data-rename={set.id}
                  aria-label={copy.renameNamed(set.name)}
                  onclick={() => startRename(set.id, set.name)}
                >
                  {copy.rename}
                </Button>
                <!-- Off while a space uses the set; the line above says which. -->
                <Button
                  variant="ghost"
                  disabled={using.length > 0}
                  aria-label={copy.deleteNamed(set.name)}
                  aria-describedby={`${uid}-${set.id}-use`}
                  onclick={() => app.askDeleteLoginSet(set.id)}
                >
                  {copy.delete}
                </Button>
              </div>
            {/if}
          </li>
        {/each}
      </ul>
    {:else}
      <p class="row none">{copy.noSignIns}</p>
    {/if}
  </SettingsGroup>
{/if}

<style>
  .row {
    position: relative;
    padding: 12px 16px;
  }

  .row + .row::before {
    content: "";
    position: absolute;
    inset-inline: 16px 0;
    top: 0;
    height: 1px;
    background: var(--color-border);
  }

  .sets {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .set {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px;
  }

  .what {
    display: grid;
    flex: 1;
    min-width: 0;
    gap: 2px;
    color: var(--color-muted);
    font-size: 0.8125rem;
  }

  .what strong {
    overflow: hidden;
    color: var(--color-text);
    font-size: 0.9375rem;
    font-weight: 600;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .buttons {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }

  .rename {
    display: grid;
    flex: 1;
    gap: 10px;
  }

  .name {
    display: grid;
    gap: 6px;
    color: var(--color-muted);
    font-size: 0.8125rem;
    font-weight: 600;
  }

  .name input {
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

  .name input:focus-visible {
    outline: none;
    box-shadow: var(--shadow-field-focus);
  }

  .none {
    margin: 0;
    color: var(--color-muted);
    font-size: 0.875rem;
  }
</style>
