<script lang="ts">
  import { tick } from "svelte";
  import type { LoginSetView } from "$shared/ipc/bindings";
  import { tabs } from "$domain/tabs";
  import * as notices from "$session/notice.svelte";
  import * as m from "$shared/i18n/messages";
  import Button from "$shared/ui/Button";
  import AccountDialog from "../account/AccountDialog.svelte";

  // The focused profile's sign-in sets. A set is made from a space's editor;
  // here it is renamed, signed out of every site, or deleted once no space
  // uses it.
  const sets = $derived(tabs.loginSets());
  const uid = $props.id();
  const list = new Intl.ListFormat(undefined, { type: "conjunction" });

  let renaming = $state<string | null>(null);
  let draft = $state("");
  let field = $state<HTMLInputElement>();
  let busy = $state<string | null>(null);
  let failed = $state<string | null>(null);
  let clearing = $state.raw<LoginSetView | null>(null);
  let deleting = $state.raw<LoginSetView | null>(null);
  let status = $state("");

  const rowId = (set: LoginSetView) => `${uid}-${set.id}`;

  async function startRename(set: LoginSetView) {
    failed = null;
    renaming = set.id;
    draft = set.name;
    await tick();
    field?.focus();
    field?.select();
  }

  async function stopRename(set: LoginSetView) {
    renaming = null;
    await tick();
    document.getElementById(`${rowId(set)}-rename`)?.focus();
  }

  async function rename(set: LoginSetView) {
    const name = draft.trim();
    if (!name || busy) return;
    if (name === set.name) {
      void stopRename(set);
      return;
    }
    busy = set.id;
    failed = null;
    try {
      const { outcome } = await tabs.renameLoginSet(set.id, name);
      if (outcome === "applied" || outcome === "no_op") void stopRename(set);
      else failed = set.id;
    } catch {
      failed = set.id;
    } finally {
      busy = null;
    }
  }

  async function clear() {
    const set = clearing;
    if (!set || busy) return;
    busy = set.id;
    failed = null;
    try {
      const response = await tabs.clearLoginSet(set.id);
      if (response.kind === "cleared" || response.kind === "partly_cleared") {
        clearing = null;
        notices.show(m.sign_ins_cleared({ name: set.name }), "data");
      } else failed = set.id;
    } catch {
      failed = set.id;
    } finally {
      busy = null;
    }
  }

  async function remove() {
    const set = deleting;
    if (!set || busy) return;
    busy = set.id;
    failed = null;
    try {
      const { outcome } = await tabs.deleteLoginSet(set.id);
      if (outcome === "applied") {
        deleting = null;
        status = m.sign_ins_deleted({ name: set.name });
      } else failed = set.id;
    } catch {
      failed = set.id;
    } finally {
      busy = null;
    }
  }
</script>

<section class="sign-ins" aria-label={m.sign_ins_list_label()}>
  {#if sets.length === 0}
    <p class="empty">{m.sign_ins_empty()}</p>
  {:else}
    <ul class="list">
      {#each sets as set (set.id)}
        {const used = $derived(set.spaces.length > 0)}
        {const spaces = $derived(list.format(set.spaces))}
        <li class="row" data-setting="sign-ins">
          {#if renaming === set.id}
            <form
              class="rename"
              onsubmit={(event) => {
                event.preventDefault();
                void rename(set);
              }}
            >
              <input
                bind:this={field}
                bind:value={draft}
                maxlength={48}
                aria-label={m.sign_ins_rename_field({ name: set.name })}
                spellcheck="false"
                autocomplete="off"
                onkeydown={(event) => {
                  if (event.key !== "Escape") return;
                  event.preventDefault();
                  event.stopPropagation();
                  void stopRename(set);
                }}
              />
              <Button size="compact" variant="ghost" onclick={() => void stopRename(set)}>
                {m.sign_ins_cancel()}
              </Button>
              <Button size="compact" type="submit" pending={busy === set.id}>
                {m.sign_ins_save()}
              </Button>
            </form>
          {:else}
            <div class="copy">
              <strong>{set.name}</strong>
              <small id={`${rowId(set)}-use`}>
                {used ? m.sign_ins_used_by({ spaces }) : m.sign_ins_unused()}
              </small>
              {#if used}<small id={`${rowId(set)}-blocked`} class="blocked">
                  {m.sign_ins_delete_blocked({ spaces })}
                </small>{/if}
            </div>
            <div class="actions">
              <Button
                id={`${rowId(set)}-rename`}
                size="compact"
                variant="ghost"
                aria-label={m.sign_ins_rename_label({ name: set.name })}
                disabled={busy !== null}
                onclick={() => void startRename(set)}
              >
                {m.sign_ins_rename()}
              </Button>
              <Button
                size="compact"
                variant="ghost"
                aria-label={m.sign_ins_clear_label({ name: set.name })}
                disabled={busy !== null}
                onclick={() => {
                  failed = null;
                  clearing = set;
                }}
              >
                {m.sign_ins_clear()}
              </Button>
              <Button
                size="compact"
                variant="danger"
                aria-label={m.sign_ins_delete_label({ name: set.name })}
                aria-describedby={used ? `${rowId(set)}-blocked` : undefined}
                disabled={used || busy !== null}
                onclick={() => {
                  failed = null;
                  deleting = set;
                }}
              >
                {m.sign_ins_delete()}
              </Button>
            </div>
          {/if}
          {#if failed === set.id && clearing === null && deleting === null}<p
              class="failed"
              role="alert"
            >
              {m.sign_ins_failed()}
            </p>{/if}
        </li>
      {/each}
    </ul>
  {/if}
  <p class="note">{m.sign_ins_main_note()}</p>
  <p class="note" role="status">{status}</p>
</section>

<AccountDialog
  bind:open={
    () => clearing !== null,
    (open) => {
      if (!open && busy === null) clearing = null;
    }
  }
  title={m.sign_ins_clear_title({ name: clearing?.name ?? "" })}
  description={m.sign_ins_clear_body()}
>
  {#if failed !== null && failed === clearing?.id}<p class="failed" role="alert">
      {m.sign_ins_failed()}
    </p>{/if}
  <footer>
    <Button disabled={busy !== null} onclick={() => (clearing = null)}>
      {m.sign_ins_cancel()}
    </Button>
    <Button variant="danger" pending={busy !== null} onclick={() => void clear()}>
      {m.sign_ins_clear_confirm()}
    </Button>
  </footer>
</AccountDialog>

<AccountDialog
  bind:open={
    () => deleting !== null,
    (open) => {
      if (!open && busy === null) deleting = null;
    }
  }
  title={m.sign_ins_delete_title()}
  description={m.sign_ins_delete_body()}
>
  {#if failed !== null && failed === deleting?.id}<p class="failed" role="alert">
      {m.sign_ins_failed()}
    </p>{/if}
  <footer>
    <Button disabled={busy !== null} onclick={() => (deleting = null)}>
      {m.sign_ins_cancel()}
    </Button>
    <Button variant="danger" pending={busy !== null} onclick={() => void remove()}>
      {m.sign_ins_delete_confirm()}
    </Button>
  </footer>
</AccountDialog>

<style>
  .sign-ins {
    margin-block-end: 34px;
  }

  .list {
    overflow: hidden;
    margin: 0;
    padding: 0;
    border-radius: var(--radius-card);
    background: var(--color-surface);
    box-shadow: var(--shadow-card);
    list-style: none;
  }

  .row {
    position: relative;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px 14px;
    box-sizing: border-box;
    min-block-size: 60px;
    padding: 12px 14px 12px 16px;
  }

  .row + .row::before {
    position: absolute;
    top: 0;
    block-size: 1px;
    background: var(--color-border);
    content: "";
    inset-inline: 16px 0;
  }

  .copy {
    display: grid;
    flex: 1;
    gap: 2px;
    min-inline-size: 0;
  }

  strong {
    overflow: hidden;
    color: var(--color-text);
    font-size: var(--text-page-title);
    font-weight: 500;
    line-height: 19px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  small {
    color: var(--color-muted);
    font-size: var(--text-label);
    line-height: 1.5;
  }

  .actions,
  .rename {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }

  .rename {
    flex: 1;
  }

  .rename input {
    flex: 1 1 160px;
    min-block-size: 32px;
    padding-inline: 10px;
    border: 1px solid var(--color-border-strong);
    border-radius: var(--radius-inset);
    color: var(--color-text);
    background: var(--color-surface);
    font: inherit;
    font-size: var(--text-body);
  }

  .rename input:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: 1px;
  }

  .failed {
    flex-basis: 100%;
    margin: 0;
    color: var(--color-danger);
    font-size: var(--text-label);
  }

  .empty,
  .note {
    margin: 12px 2px 0;
    color: var(--color-muted);
    font-size: var(--text-label);
    line-height: 1.5;
  }

  .empty {
    margin-block-start: 0;
  }
</style>
