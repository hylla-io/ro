<script lang="ts">
  import * as m from "$shared/i18n/messages";
  import type {
    KeySetProviderInput,
    KeySetProviderView,
    KeySetsStatus,
    KeySetView,
    RemovedKeySet,
    WorkModelProvider,
  } from "$shared/ipc/bindings";
  import { keyedProviders, providerName } from "$domain/ai";
  import {
    faultText,
    inputs,
    keySets,
    madeOnText,
    needsYesText,
    onlyText,
    removedWords,
    roomsText,
    serverChangedText,
    standingText,
    withChange,
    withProvider,
    withoutProvider,
  } from "$domain/key-sets";
  import { tabs } from "$domain/tabs";
  import { isComposing } from "$shared/lib/keyboard";
  import { bareName, setName } from "$shared/lib/shown-name";
  import Button from "$shared/ui/Button";
  import Field from "$shared/ui/Field";
  import Select from "$shared/ui/Select";
  import SettingsGroup from "$shared/ui/SettingsGroup";
  import AccountDialog from "./account/AccountDialog.svelte";
  import { onMount, tick } from "svelte";

  /*
   * Settings › AI › Key sets: named groups of AI keys a room can use. A
   * set's name, server addresses and models reach the other computers, which
   * use it and never change it; its keys stay on the computer they were typed
   * on, and each row says where they are. A key, a yes and an edit go with
   * the address the row shows, so none is kept for another. Shown only where
   * there is more than one computer.
   */
  let status = $state.raw<KeySetsStatus | null>(null);
  let adding = $state(false);
  let draft = $state("");
  let renaming = $state<string | null>(null);
  let open = $state<string | null>(null);
  let entering = $state<string | null>(null);
  let secret = $state("");
  let removing = $state.raw<KeySetView | null>(null);
  let busy = $state(false);
  let said = $state("");
  let error = $state<string | null>(null);
  let disposed = false;
  let epoch = 0;
  const uid = $props.id();

  const roomNames = $derived(new Map(tabs.spaces().map((space) => [space.id, space.name])));
  const rowId = (set: KeySetView) => `${uid}-${set.id}`;
  const keyId = (set: KeySetView, provider: WorkModelProvider) => `${set.id}:${provider}`;
  /** A set on another computer's own server is used, and given keys, only there. */
  const usable = (set: KeySetView) => !set.only_on || set.only_here;
  const changeable = (set: KeySetView) => set.editable && usable(set);

  async function read() {
    const at = ++epoch;
    const next = await keySets.status();
    if (!disposed && at === epoch && next) status = next;
  }

  onMount(() => {
    void read();
    const reread = () => void read();
    window.addEventListener("focus", reread);
    return () => {
      disposed = true;
      window.removeEventListener("focus", reread);
    };
  });

  /** One change at a time; shows what native holds after it. True when kept. */
  async function send(change: () => Promise<KeySetsStatus | null>, done?: string) {
    ++epoch;
    busy = true;
    error = null;
    const answered = await change();
    busy = false;
    if (disposed) return false;
    if (!answered) {
      error = m.key_sets_failed();
      await read();
      return false;
    }
    status = answered;
    if (answered.fault) {
      error = faultText(answered.fault);
      return false;
    }
    if (done) said = done;
    return true;
  }

  function focusIn(form: string) {
    document.getElementById(form)?.querySelector("input")?.focus();
  }

  function escape(event: KeyboardEvent, stop: () => void) {
    if (event.key !== "Escape" || isComposing(event)) return;
    event.preventDefault();
    event.stopPropagation();
    stop();
  }

  async function startAdd() {
    draft = "";
    adding = true;
    await tick();
    focusIn(`${uid}-add-form`);
  }

  async function stopAdd() {
    adding = false;
    await tick();
    document.getElementById(`${uid}-add`)?.focus();
  }

  async function add() {
    const name = draft.trim();
    if (!name || busy) return;
    if (await send(() => keySets.add(name), m.key_sets_added({ name }))) void stopAdd();
  }

  async function startRename(set: KeySetView) {
    draft = bareName(set.name);
    renaming = set.id;
    await tick();
    focusIn(`${rowId(set)}-rename-form`);
  }

  async function stopRename(set: KeySetView) {
    renaming = null;
    await tick();
    document.getElementById(`${rowId(set)}-rename`)?.focus();
  }

  async function rename(set: KeySetView) {
    const name = draft.trim();
    if (!name || busy) return;
    if (name === bareName(set.name) || (await send(() => keySets.rename(set.id, name))))
      void stopRename(set);
  }

  async function remove(set: KeySetView) {
    if (await send(() => keySets.remove(set.id), m.key_sets_removed({ name: setName(set.name) }))) {
      removing = null;
      if (open === set.id) open = null;
      await tick();
      document.getElementById(`${uid}-add`)?.focus();
    }
  }

  /** Deletes here the keys of a set another computer removed; the focus goes
   *  to the row that takes its place, or to the group's first button. */
  async function deleteKeys(set: RemovedKeySet) {
    if (busy || !status) return;
    const list = status.removed_here;
    const at = list.findIndex((each) => each.id === set.id);
    const next = list[at + 1] ?? list[at - 1];
    if (await send(() => keySets.deleteKeys(set.id), m.key_sets_keys_deleted())) {
      await tick();
      const still = next && status?.removed_here.some((each) => each.id === next.id);
      (still
        ? document.getElementById(`${uid}-removed-${next.id}`)
        : document.getElementById(`${uid}-add`)
      )?.focus();
    }
  }

  function providers(set: KeySetView, next: KeySetProviderInput[], done?: string) {
    return send(() => keySets.setProviders(set.id, inputs(set), next), done);
  }

  async function saveProvider(set: KeySetView, provider: WorkModelProvider, form: HTMLFormElement) {
    const data = new FormData(form);
    const endpoint = String(data.get("endpoint") ?? "");
    const model = String(data.get("model") ?? "");
    await providers(set, withChange(set, provider, endpoint, model), m.key_sets_saved());
  }

  async function startKey(set: KeySetView, provider: WorkModelProvider) {
    secret = "";
    entering = keyId(set, provider);
    await tick();
    focusIn(`${uid}-key-form`);
  }

  async function stopKey(set: KeySetView, provider: WorkModelProvider) {
    secret = "";
    entering = null;
    await tick();
    document.getElementById(`${rowId(set)}-${provider}-key`)?.focus();
  }

  async function saveKey(set: KeySetView, { provider, endpoint }: KeySetProviderView) {
    const typed = secret;
    if (!typed.trim() || busy) return;
    const kept = await send(
      () => keySets.enterKey(set.id, provider, endpoint, typed),
      m.key_sets_key_saved({ provider: providerName(provider) }),
    );
    secret = "";
    if (kept) void stopKey(set, provider);
  }

  /** Allows the server the row names on this computer; the button goes with
   *  the answer, so the focus goes to the key button beside it. */
  async function useServer(
    set: KeySetView,
    { provider, models }: KeySetProviderView,
    server: string,
  ) {
    if (busy) return;
    const kept = await send(
      () => keySets.useServer(set.id, server, models),
      m.key_sets_server_allowed({ server }),
    );
    if (!kept) return;
    await tick();
    (
      document.getElementById(`${rowId(set)}-${provider}-key`) ??
      document.getElementById(`${rowId(set)}-toggle`)
    )?.focus();
  }

  const addable = (set: KeySetView) =>
    keyedProviders.filter((provider) => !set.providers.some((each) => each.provider === provider));
</script>

{#if status?.shows}
  <SettingsGroup title={m.key_sets_title()} description={m.key_sets_note()}>
    <ul class="sets" aria-label={m.key_sets_title()}>
      <li class="set">
        <div class="copy">
          <h3>{m.key_sets_this_computer()}</h3>
          <p>{m.key_sets_this_computer_note()}</p>
        </div>
      </li>
      {#each status.sets as set (set.id)}
        {@const only = onlyText(set)}
        {@const made = madeOnText(set)}
        {@const setText = setName(set.name)}
        <li class="set">
          {#if renaming === set.id}
            <form
              id={`${rowId(set)}-rename-form`}
              class="inline"
              onsubmit={(event) => {
                event.preventDefault();
                void rename(set);
              }}
            >
              <Field
                label={m.key_sets_rename_field({ name: setText })}
                labelHidden
                maxlength={40}
                autocomplete="off"
                spellcheck="false"
                bind:value={draft}
                onkeydown={(event) => escape(event, () => void stopRename(set))}
              />
              <Button size="compact" variant="ghost" onclick={() => void stopRename(set)}>
                {m.key_sets_cancel()}
              </Button>
              <Button size="compact" type="submit" pending={busy} disabled={!draft.trim()}>
                {m.key_sets_save()}
              </Button>
            </form>
          {:else}
            <div class="head">
              <div class="copy">
                <h3 id={`${rowId(set)}-name`}>{setText}</h3>
                <p>{standingText(set.standing)}</p>
                {#if made}<p>{made}</p>{/if}
                {#if only}<p>{only}</p>{/if}
                {#if set.rooms.length}<p>
                    {m.key_sets_used_by({ rooms: roomsText(set.rooms, roomNames) })}
                  </p>{/if}
              </div>
              <div class="actions">
                <Button
                  id={`${rowId(set)}-toggle`}
                  size="compact"
                  variant="ghost"
                  aria-label={m.key_sets_providers_label({ name: setText })}
                  aria-expanded={open === set.id}
                  aria-controls={`${rowId(set)}-providers`}
                  onclick={() => (open = open === set.id ? null : set.id)}
                >
                  {m.key_sets_providers()}
                </Button>
                {#if set.editable}<Button
                    id={`${rowId(set)}-rename`}
                    size="compact"
                    variant="ghost"
                    aria-label={m.key_sets_rename_label({ name: setText })}
                    disabled={busy}
                    onclick={() => void startRename(set)}
                  >
                    {m.key_sets_rename()}
                  </Button>
                  <Button
                    size="compact"
                    variant="danger"
                    aria-label={m.key_sets_remove_label({ name: setText })}
                    disabled={busy}
                    onclick={() => (removing = set)}
                  >
                    {m.key_sets_remove()}
                  </Button>{/if}
              </div>
            </div>
          {/if}
          {#if open === set.id}
            <div class="providers" id={`${rowId(set)}-providers`}>
              {#if set.providers.length === 0}<p class="empty">{m.key_sets_no_providers()}</p>{/if}
              <ul class="provider-list">
                {#each set.providers as each (each.provider)}
                  {@const name = providerName(each.provider)}
                  {@const changed = serverChangedText(set, each)}
                  {@const asks = needsYesText(set, each)}
                  <li class="provider">
                    <h4>{name}</h4>
                    <p class="key-state">
                      {changed ??
                        (each.key_here ? m.key_sets_key_here() : m.key_sets_key_missing())}
                    </p>
                    {#if asks}
                      <p class="key-state asks">{asks.line}</p>
                      <div class="buttons">
                        <Button
                          size="compact"
                          aria-label={asks.label}
                          disabled={busy}
                          onclick={() => void useServer(set, each, asks.server)}
                        >
                          {m.key_sets_use_server()}
                        </Button>
                      </div>
                    {/if}
                    {#if changeable(set)}
                      <form
                        class="fields"
                        onsubmit={(event) => {
                          event.preventDefault();
                          void saveProvider(set, each.provider, event.currentTarget);
                        }}
                      >
                        {#if each.provider === "compatible"}<Field
                            name="endpoint"
                            label={m.key_sets_endpoint()}
                            placeholder="http://localhost:11434/v1"
                            type="url"
                            autocomplete="off"
                            spellcheck="false"
                            value={each.endpoint ?? ""}
                          />{/if}
                        <Field
                          name="model"
                          label={m.key_sets_model()}
                          hint={m.key_sets_model_hint()}
                          autocomplete="off"
                          spellcheck="false"
                          value={each.models[0] ?? ""}
                        />
                        <div class="buttons">
                          <Button
                            size="compact"
                            type="submit"
                            aria-label={m.key_sets_save_provider({
                              provider: name,
                              name: setText,
                            })}
                            disabled={busy}
                          >
                            {m.key_sets_save()}
                          </Button>
                          <Button
                            size="compact"
                            variant="ghost"
                            aria-label={m.key_sets_remove_provider_label({
                              provider: name,
                              name: setText,
                            })}
                            disabled={busy}
                            onclick={() =>
                              void providers(
                                set,
                                withoutProvider(set, each.provider),
                                m.key_sets_saved(),
                              )}
                          >
                            {m.key_sets_remove_provider()}
                          </Button>
                        </div>
                      </form>
                    {:else if each.endpoint || each.models.length}
                      <p class="key-state asks">
                        {[each.endpoint, ...each.models].filter(Boolean).join(" · ")}
                      </p>
                    {/if}
                    {#if usable(set)}
                      {#if status.can_keep && (each.provider !== "compatible" || each.endpoint)}
                        {#if entering === keyId(set, each.provider)}
                          <form
                            id={`${uid}-key-form`}
                            class="fields"
                            onsubmit={(event) => {
                              event.preventDefault();
                              void saveKey(set, each);
                            }}
                          >
                            <Field
                              label={m.key_sets_key_field({ provider: name, name: setText })}
                              hint={m.key_sets_key_hint()}
                              type="password"
                              autocomplete="off"
                              spellcheck="false"
                              bind:value={secret}
                              onkeydown={(event) =>
                                escape(event, () => void stopKey(set, each.provider))}
                            />
                            <div class="buttons">
                              <Button
                                size="compact"
                                variant="ghost"
                                onclick={() => void stopKey(set, each.provider)}
                              >
                                {m.key_sets_cancel()}
                              </Button>
                              <Button
                                size="compact"
                                variant="primary"
                                type="submit"
                                pending={busy}
                                disabled={!secret.trim()}
                              >
                                {m.key_sets_save_key()}
                              </Button>
                            </div>
                          </form>
                        {:else}
                          <div class="buttons">
                            <Button
                              id={`${rowId(set)}-${each.provider}-key`}
                              size="compact"
                              aria-label={m.key_sets_enter_key_label({
                                provider: name,
                                name: setText,
                              })}
                              disabled={busy}
                              onclick={() => void startKey(set, each.provider)}
                            >
                              {each.key_here ? m.key_sets_replace_key() : m.key_sets_enter_key()}
                            </Button>
                            {#if each.key_here}<Button
                                size="compact"
                                variant="ghost"
                                aria-label={m.key_sets_clear_key_label({
                                  provider: name,
                                  name: setText,
                                })}
                                disabled={busy}
                                onclick={() =>
                                  void send(
                                    () => keySets.clearKey(set.id, each.provider),
                                    m.key_sets_key_cleared({ provider: name }),
                                  )}
                              >
                                {m.key_sets_clear_key()}
                              </Button>{/if}
                          </div>
                        {/if}
                      {/if}
                    {/if}
                  </li>
                {/each}
              </ul>
              {#if changeable(set) && addable(set).length}
                <div class="add-provider">
                  {#key set.providers.length}<Select
                      label={m.key_sets_add_provider_label({ name: setText })}
                      options={[
                        { value: "", label: m.key_sets_add_provider() },
                        ...addable(set).map((provider) => ({
                          value: provider,
                          label: providerName(provider),
                        })),
                      ]}
                      value=""
                      disabled={busy}
                      onchange={(value) => {
                        if (value)
                          void providers(
                            set,
                            withProvider(set, value as WorkModelProvider),
                            m.key_sets_saved(),
                          );
                      }}
                    />{/key}
                </div>
              {/if}
            </div>
          {/if}
        </li>
      {/each}
      {#each status.removed_here as gone (gone.id)}
        {@const words = removedWords(gone)}
        <li class="set">
          <div class="head">
            <div class="copy">
              <h3>{words.title}</h3>
              <p>{words.line}</p>
            </div>
            <div class="actions">
              <Button
                id={`${uid}-removed-${gone.id}`}
                size="compact"
                variant="danger"
                aria-label={words.label}
                disabled={busy}
                onclick={() => void deleteKeys(gone)}
              >
                {m.key_sets_delete_keys()}
              </Button>
            </div>
          </div>
        </li>
      {/each}
    </ul>
    {#if adding}
      <form
        id={`${uid}-add-form`}
        class="add-form inline"
        onsubmit={(event) => {
          event.preventDefault();
          void add();
        }}
      >
        <Field
          label={m.key_sets_name_field()}
          labelHidden
          placeholder={m.key_sets_name_field()}
          maxlength={40}
          autocomplete="off"
          spellcheck="false"
          bind:value={draft}
          onkeydown={(event) => escape(event, () => void stopAdd())}
        />
        <Button size="compact" variant="ghost" onclick={() => void stopAdd()}>
          {m.key_sets_cancel()}
        </Button>
        <Button size="compact" type="submit" pending={busy} disabled={!draft.trim()}>
          {m.key_sets_add_save()}
        </Button>
      </form>
    {:else}
      <div class="add">
        <Button id={`${uid}-add`} size="compact" disabled={busy} onclick={() => void startAdd()}>
          {m.key_sets_add()}
        </Button>
      </div>
    {/if}
    {#if !status.can_keep}<p class="note">{m.key_sets_cannot_keep()}</p>{/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <p class="sr-only" aria-live="polite">{said}</p>
  </SettingsGroup>

  <AccountDialog
    bind:open={
      () => removing !== null,
      (next) => {
        if (!next && !busy) removing = null;
      }
    }
    title={m.key_sets_remove_title({ name: setName(removing?.name) })}
    description={removing?.rooms.length
      ? m.key_sets_remove_used({ rooms: roomsText(removing.rooms, roomNames) })
      : m.key_sets_remove_body()}
  >
    {#if removing?.rooms.length}<p class="dialog-note">{m.key_sets_remove_body()}</p>{/if}
    {#if error && removing}<p class="error" role="alert">{error}</p>{/if}
    <footer>
      <Button disabled={busy} onclick={() => (removing = null)}>{m.key_sets_cancel()}</Button>
      <Button
        variant="danger"
        pending={busy}
        onclick={() => {
          if (removing) void remove(removing);
        }}
      >
        {m.key_sets_remove_confirm()}
      </Button>
    </footer>
  </AccountDialog>
{/if}

<style>
  .sets,
  .provider-list {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .set {
    position: relative;
    box-sizing: border-box;
    min-height: var(--row-page);
    padding: 12px 18px 12px 14px;
  }

  .set + .set::before {
    content: "";
    position: absolute;
    inset-inline: 14px 0;
    top: 0;
    height: 1px;
    background: var(--color-border);
  }

  .head,
  .inline {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 12px;
  }

  .inline :global(.ui-field) {
    flex: 1 1 12rem;
  }

  .copy {
    flex: 1;
    min-width: 0;
  }

  h3 {
    margin: 0;
    color: var(--color-text);
    font-size: var(--text-page-title);
    font-weight: 500;
    line-height: 19px;
    letter-spacing: -0.008em;
    overflow-wrap: anywhere;
  }

  h4 {
    margin: 0;
    color: var(--color-text);
    font-size: var(--text-label);
    font-weight: 550;
  }

  .copy p,
  .key-state,
  .empty {
    margin: 2px 0 0;
    color: var(--color-muted);
    font-size: var(--text-label);
    line-height: 1.5;
  }

  .asks {
    overflow-wrap: anywhere;
  }

  .actions,
  .buttons {
    display: flex;
    flex-wrap: wrap;
    flex: none;
    gap: 4px;
  }

  .providers {
    display: grid;
    gap: 12px;
    margin-block-start: 12px;
    padding-inline-start: 12px;
    border-inline-start: 2px solid var(--color-border);
  }

  .provider {
    display: grid;
    gap: 6px;
  }

  .provider + .provider {
    padding-block-start: 12px;
    border-block-start: 1px solid var(--color-border);
  }

  .fields {
    display: grid;
    gap: 8px;
  }

  .add,
  .add-form {
    padding: 12px 18px 12px 14px;
  }

  .note,
  .error,
  .dialog-note {
    margin: 0;
    padding: 4px 18px 14px;
    font-size: var(--text-label);
    line-height: 1.5;
  }

  .note,
  .dialog-note {
    color: var(--color-muted);
  }

  .error {
    color: var(--color-danger);
  }

  .dialog-note {
    padding: 0;
  }

  footer {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
</style>
