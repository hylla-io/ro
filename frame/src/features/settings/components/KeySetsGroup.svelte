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
    keyFieldText,
    keySets,
    madeOnText,
    modelsChangedText,
    needsYesText,
    onlyText,
    removedWords,
    roomsText,
    seen,
    serverChangedText,
    standingText,
    stillThere,
    type Seen,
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
   * the address and the models the row showed when it was begun, so none is
   * kept for another. Shown only where there is more than one computer, or
   * where keys of sets that ended are still stored.
   */
  let status = $state.raw<KeySetsStatus | null>(null);
  let adding = $state(false);
  let draft = $state("");
  let renaming = $state<string | null>(null);
  let open = $state<string | null>(null);
  /** The row a key is being typed for, as it was when the form opened. */
  let entering = $state.raw<Seen | null>(null);
  let secret = $state("");
  let removing = $state.raw<KeySetView | null>(null);
  let busy = $state(false);
  let said = $state("");
  /** What changed under the person's hands, in words that stay in view. */
  let notice = $state("");
  /** The last keys of a computer that is alone went: the group stays to say so. */
  let emptied = $state(false);
  let error = $state<string | null>(null);
  let disposed = false;
  let epoch = 0;
  const uid = $props.id();

  const roomNames = $derived(new Map(tabs.spaces().map((space) => [space.id, space.name])));
  const rowId = (set: KeySetView) => `${uid}-${set.id}`;
  const keyButton = (set: string, provider: WorkModelProvider) => `${uid}-${set}-${provider}-key`;
  const yesButton = (set: string, provider: WorkModelProvider) => `${uid}-${set}-${provider}-yes`;
  const isEntering = (set: KeySetView, provider: WorkModelProvider) =>
    entering?.set === set.id && entering.provider === provider;
  const asks = (each: KeySetProviderView) => each.needs_yes || each.models_changed;
  /** A set on another computer's own server is used, and given keys, only there. */
  const usable = (set: KeySetView) => !set.only_on || set.only_here;
  const changeable = (set: KeySetView) => set.editable && usable(set);

  async function read() {
    const at = ++epoch;
    const next = await keySets.status();
    if (!disposed && at === epoch && next) await take(next);
  }

  const byId = (...ids: string[]) =>
    ids.map((id) => document.getElementById(id)).find((each) => each !== null);

  /** The row's key button, else the set's first button, else the group's. */
  const nearest = (set: string, provider: WorkModelProvider) =>
    byId(keyButton(set, provider), `${uid}-${set}-toggle`, `${uid}-add`);

  /** Shows what native holds now. A key is typed, and a yes given, only for
   *  what its person saw: when that row changed meanwhile, the key form closes
   *  and keeps nothing, a question is asked anew, and words say so (`tell`
   *  false: an alert says it already). */
  async function take(next: KeySetsStatus, tell = true) {
    const before = status?.sets ?? [];
    status = next;
    const typed = entering;
    if (typed && !stillThere(next.sets, typed)) {
      entering = null;
      secret = "";
      if (tell) notice = m.key_sets_row_changed();
      await tick();
      nearest(typed.set, typed.provider)?.focus();
    }
    const set = before.find((each) => each.id === open);
    for (const each of set?.providers ?? []) {
      if (!set || !asks(each)) continue;
      const saw = seen(set, each);
      const now = next.sets
        .find((one) => one.id === set.id)
        ?.providers.find((one) => one.provider === each.provider);
      const focused = document.activeElement?.id === yesButton(set.id, each.provider);
      const changed = !stillThere(next.sets, saw);
      if (changed && now && asks(now) && tell) notice = m.key_sets_question_changed();
      if (!focused || (!changed && now && asks(now))) continue;
      await tick();
      nearest(set.id, each.provider)?.focus();
    }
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
    notice = "";
    const answered = await change();
    busy = false;
    if (disposed) return false;
    if (!answered) {
      error = m.key_sets_failed();
      await read();
      return false;
    }
    await take(answered, answered.fault !== "moved");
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

  /** Deletes here the keys of a set that ended; the focus goes to the row that
   *  takes its place, or to the group's first button, or, on a computer that
   *  is alone and has no more of them, to the words that say they are gone. */
  async function deleteKeys(set: RemovedKeySet) {
    if (busy || !status) return;
    const list = status.removed_here;
    const at = list.findIndex((each) => each.id === set.id);
    const next = list[at + 1] ?? list[at - 1];
    if (await send(() => keySets.deleteKeys(set.id), m.key_sets_keys_deleted())) {
      if (!status?.shows) emptied = true;
      await tick();
      const still = next && status?.removed_here.some((each) => each.id === next.id);
      (still
        ? document.getElementById(`${uid}-removed-${next.id}`)
        : byId(`${uid}-add`, `${uid}-emptied`)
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

  async function startKey(set: KeySetView, provider: KeySetProviderView) {
    secret = "";
    notice = "";
    entering = seen(set, provider);
    await tick();
    focusIn(`${uid}-key-form`);
  }

  async function stopKey(set: KeySetView, provider: WorkModelProvider) {
    secret = "";
    entering = null;
    await tick();
    document.getElementById(keyButton(set.id, provider))?.focus();
  }

  async function saveKey(set: KeySetView) {
    const typed = secret;
    const saw = entering;
    if (!saw || !typed.trim() || busy) return;
    const { provider, server, models } = saw;
    const kept = await send(
      () => keySets.enterKey(set.id, provider, server, models, typed),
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
    nearest(set.id, provider)?.focus();
  }

  /** Lets the key saved here be used with the models the row names. */
  async function useModels(set: KeySetView, { provider, endpoint, models }: KeySetProviderView) {
    if (busy) return;
    const kept = await send(
      () => keySets.useModels(set.id, provider, endpoint, models),
      m.key_sets_models_allowed(),
    );
    if (!kept) return;
    await tick();
    nearest(set.id, provider)?.focus();
  }

  const addable = (set: KeySetView) =>
    keyedProviders.filter((provider) => !set.providers.some((each) => each.provider === provider));
</script>

{#if status && (status.shows || emptied)}
  <SettingsGroup
    title={m.key_sets_title()}
    description={status.alone ? undefined : m.key_sets_note()}
  >
    {#if status.shows}<ul class="sets" aria-label={m.key_sets_title()}>
        {#if !status.alone}<li class="set">
            <div class="copy">
              <h3>{m.key_sets_this_computer()}</h3>
              <p>{m.key_sets_this_computer_note()}</p>
            </div>
          </li>{/if}
        {#each status.sets as set (set.id)}
          {const only = $derived(onlyText(set))}
          {const made = $derived(madeOnText(set))}
          {const setText = $derived(setName(set.name))}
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
                {#if set.providers.length === 0}<p class="empty">
                    {m.key_sets_no_providers()}
                  </p>{/if}
                <ul class="provider-list">
                  {#each set.providers as each (each.provider)}
                    {const name = $derived(providerName(each.provider))}
                    {const changed = $derived(serverChangedText(set, each))}
                    {const allow = $derived(needsYesText(set, each))}
                    {const models = $derived(modelsChangedText(set, each))}
                    {const stored = $derived(each.key_here || each.models_changed)}
                    <li class="provider">
                      <h4>{name}</h4>
                      <p class="key-state">
                        {changed ?? (stored ? m.key_sets_key_here() : m.key_sets_key_missing())}
                      </p>
                      <!-- Made anew when it asks about something else: a press that
                         began on the old question answers nothing. -->
                      {#key JSON.stringify([each.endpoint, each.models])}
                        {#if allow}
                          <p class="key-state asks">{allow.line}</p>
                          <div class="buttons">
                            <Button
                              id={yesButton(set.id, each.provider)}
                              size="compact"
                              aria-label={allow.label}
                              disabled={busy}
                              onclick={() => void useServer(set, each, allow.server)}
                            >
                              {m.key_sets_use_server()}
                            </Button>
                          </div>
                        {:else if models}
                          <p class="key-state asks">{models.line}</p>
                          <div class="buttons">
                            <Button
                              id={yesButton(set.id, each.provider)}
                              size="compact"
                              aria-label={models.label}
                              disabled={busy}
                              onclick={() => void useModels(set, each)}
                            >
                              {m.key_sets_use_models()}
                            </Button>
                          </div>
                        {/if}
                      {/key}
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
                          {#if isEntering(set, each.provider)}
                            <form
                              id={`${uid}-key-form`}
                              class="fields"
                              onsubmit={(event) => {
                                event.preventDefault();
                                void saveKey(set);
                              }}
                            >
                              <Field
                                label={keyFieldText(setText, name, entering?.server ?? null)}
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
                                id={keyButton(set.id, each.provider)}
                                size="compact"
                                aria-label={m.key_sets_enter_key_label({
                                  provider: name,
                                  name: setText,
                                })}
                                disabled={busy}
                                onclick={() => void startKey(set, each)}
                              >
                                {stored ? m.key_sets_replace_key() : m.key_sets_enter_key()}
                              </Button>
                              {#if stored}<Button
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
          {const words = $derived(removedWords(gone))}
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
      </ul>{:else}
      <p id={`${uid}-emptied`} class="note emptied" tabindex="-1">{m.key_sets_keys_deleted()}</p>
    {/if}
    {#if status.alone}
      <!-- Alone: no set to make, only keys to delete. -->
    {:else if adding}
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
    {#if !status.can_keep && !status.alone}<p class="note">{m.key_sets_cannot_keep()}</p>{/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <!-- Always here, so what changed is heard when it comes. -->
    <p class={notice ? "note" : "sr-only"} role="status">{notice}</p>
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

  /* A key field is named by the whole address it goes to. */
  .fields :global(label) {
    overflow-wrap: anywhere;
  }

  .emptied {
    padding-block-start: 12px;
  }

  .emptied:focus-visible {
    outline: 2px solid var(--color-ring);
    outline-offset: -2px;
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
