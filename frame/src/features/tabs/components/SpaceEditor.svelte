<script lang="ts">
  import * as m from "$shared/i18n/messages";
  import { Tick02Icon, UnavailableIcon } from "@hugeicons/core-free-icons";
  import type {
    SpaceIconView,
    SpaceLoginInputV1,
    SpaceThemeView,
    SpaceView,
  } from "$shared/ipc/bindings";
  import { tabs } from "$domain/tabs";
  import { palette, theme as appearance } from "$domain/appearance";
  import { preferences } from "$domain/preferences";
  import { devices, devicesCopy } from "$domain/devices";
  import Button from "$shared/ui/Button";
  import Icon from "$shared/ui/Icon";
  import { onMount, untrack } from "svelte";
  import "./space-hue.css";
  import SpaceLookFields from "./SpaceLookFields.svelte";
  import RoomPrivacy from "./RoomPrivacy.svelte";
  import AgentWorkFields from "./AgentWorkFields.svelte";

  let {
    space,
    fresh = false,
    deletable,
    onclose,
  }: {
    space: SpaceView;
    /** Made a moment ago: its name is selected, ready to be typed over. */
    fresh?: boolean;
    deletable: boolean;
    /** `done` when the person finished here rather than stepping back. */
    onclose: (done: boolean) => void;
  } = $props();

  // Every change applies as it is made. The editor keeps what it opened on,
  // so Escape can put the space back exactly as it was.
  const id = untrack(() => space.id);
  const owner = untrack(() => tabs.profile()?.id);
  const sameProfile = () => owner !== undefined && owner === tabs.profile()?.id;
  const original = untrack(() => ({
    name: space.name,
    icon: space.icon,
    color: space.color,
    theme: space.theme,
  }));
  let name = $state(original.name);
  let icon = $state<SpaceIconView | null>(original.icon);
  let color = $state(original.color);
  let chosen = $state<SpaceThemeView | null>(original.theme);
  let failed = $state(false);
  let confirming = $state(false);
  // The question before forget on quit turns on, in the privacy rows.
  let forgetAsking = $state(false);
  let deleting = $state(false);
  let deleteFailed = $state(false);
  let field = $state<HTMLInputElement>();
  let named = $state(original.name);
  let dirty = false;
  let sending = $state(false);
  let finishing = $state(false);
  let disposed = false;
  let again = false;
  let typing: ReturnType<typeof setTimeout> | undefined;
  const uid = $props.id();

  // Sign-ins change only when the person picks other ones, never by Escape:
  // native asks before open pages reload, and the picker shows what native
  // holds, so a question declined puts it back by itself.
  const NEW_SIGN_INS = "new";
  const live = $derived(tabs.spaces().find((entry) => entry.id === id));
  const signIns = $derived(live?.login ?? null);
  // Protection is offered only where this platform keeps it.
  const protection = $derived(tabs.protectionAvailable() ? (live?.protection ?? []) : []);
  const sets = $derived(tabs.loginSets());
  // The other rooms on the same sign-ins: a store forgets for all of them.
  const sharing = $derived(
    tabs
      .spaces()
      .filter((entry) => entry.id !== id && (entry.login ?? null) === signIns)
      .map((entry) => entry.name),
  );
  const privateWindow = $derived(tabs.profile()?.kind === "incognito");
  // Sign-ins are offered only where this platform keeps sets.
  const offersSignIns = $derived(!privateWindow && tabs.loginSetsAvailable());
  let picker = $state<HTMLSelectElement>();
  let naming = $state(false);
  let newName = $state("");
  let nameField = $state<HTMLInputElement>();
  let login: SpaceLoginInputV1 | undefined;

  $effect(() => {
    const shown = signIns ?? "";
    if (picker && !naming && picker.value !== shown) picker.value = shown;
  });

  function pickSignIns(value: string) {
    if (value === NEW_SIGN_INS) {
      naming = true;
      newName = "";
      queueMicrotask(() => nameField?.focus());
      return;
    }
    naming = false;
    login = value === "" ? { kind: "main" } : { kind: "set", id: value };
    void settlePicker();
  }

  /** Once native answered, the picker shows what it holds: a question
   *  still open, or declined, leaves the space's sign-ins as they were. */
  async function settlePicker() {
    await commit();
    if (picker && !naming) picker.value = signIns ?? "";
  }

  function stopNaming() {
    naming = false;
    if (picker) picker.value = signIns ?? "";
    picker?.focus();
  }

  function addSignIns() {
    const chosen = newName.trim();
    if (!chosen) {
      nameField?.focus();
      return;
    }
    naming = false;
    login = { kind: "new", name: chosen };
    void settlePicker();
    picker?.focus();
  }

  async function commit() {
    clearTimeout(typing);
    typing = undefined;
    if (sending) {
      again = true;
      return;
    }
    sending = true;
    do {
      if (!sameProfile()) {
        failed = true;
        break;
      }
      again = false;
      named = name.trim() || named;
      try {
        const asked = login;
        login = undefined;
        const look = { icon, color, theme: chosen };
        const { outcome } = await (asked === undefined
          ? tabs.updateSpace(id, named, look)
          : tabs.updateSpace(id, named, look, asked));
        failed = outcome !== "applied" && outcome !== "no_op";
      } catch {
        failed = true;
      }
    } while (again);
    sending = false;
    if (finishing) {
      finishing = false;
      if (!failed && !disposed && sameProfile()) onclose(true);
    }
  }

  function change(apply: () => void) {
    finishing = false;
    apply();
    dirty = true;
    void commit();
  }

  function typeName(text: string) {
    finishing = false;
    name = text;
    dirty = true;
    clearTimeout(typing);
    // A name lands once typing pauses, so every key is not a write.
    typing = setTimeout(() => void commit(), 450);
  }

  function done(event: SubmitEvent) {
    event.preventDefault();
    if (finishing || confirming || deleting) return;
    if (!sending && typing === undefined && !failed) {
      onclose(true);
      return;
    }
    // A name can still be waiting on its timer or on an earlier change.
    finishing = true;
    if (!sending || typing !== undefined) void commit();
  }

  function restore() {
    finishing = false;
    if (dirty) {
      name = original.name;
      icon = original.icon;
      color = original.color;
      chosen = original.theme;
      void commit();
    }
    onclose(false);
  }

  async function remove() {
    if (deleting || sending || !sameProfile()) return;
    deleting = true;
    deleteFailed = false;
    try {
      const { outcome } = await tabs.deleteSpace(id);
      if (disposed || !sameProfile()) return;
      if (outcome === "applied") onclose(true);
      else deleteFailed = true;
    } catch {
      deleteFailed = true;
    } finally {
      deleting = false;
    }
  }

  const appTheme = $derived(
    palette.resolveTheme(preferences.value("ui.theme"), preferences.value("ui.theme-custom")),
  );
  // The app's own custom theme can be worn by a space too.
  const customSeeds = $derived(
    chosen?.kind === "custom"
      ? chosen.seeds
      : appTheme.custom
        ? preferences.value("ui.theme-custom")
        : null,
  );
  const mode = () =>
    document.documentElement.dataset.theme === "light" ? ("light" as const) : ("dark" as const);
  const keyOf = (value: SpaceThemeView | null) =>
    value === null ? "" : value.kind === "preset" ? `preset:${value.id}` : `custom:${value.seeds}`;
  const same = (a: SpaceThemeView | null, b: SpaceThemeView | null) => keyOf(a) === keyOf(b);
  const themeName = $derived(
    chosen === null
      ? m.space_theme_none()
      : chosen.kind === "preset"
        ? (palette.preset(chosen.id)?.name ?? chosen.id)
        : m.space_theme_custom(),
  );

  // The window wears the chosen theme while the editor is open, even for a
  // space that is not the one shown.
  $effect(() => {
    const next = chosen;
    if (next === null) appearance.previewTheme(appTheme.spec);
    else if (next.kind === "preset")
      appearance.previewTheme(palette.forkOf(palette.preset(next.id) ?? palette.presets[0]!));
    else appearance.previewTheme(palette.parseTheme(next.seeds));
  });
  // Heard window-wide and first, since WebKit does not focus a pressed button.
  $effect(() => {
    const escape = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.isComposing || event.keyCode === 229) return;
      // The question over the editor takes Escape: it cancels the question
      // and leaves the editor as it is.
      if (tabs.storeAsk()) return;
      event.preventDefault();
      event.stopPropagation();
      if (deleting) return;
      if (forgetAsking) forgetAsking = false;
      else if (confirming) confirming = false;
      else if (naming) stopNaming();
      else restore();
    };
    window.addEventListener("keydown", escape, true);
    return () => window.removeEventListener("keydown", escape, true);
  });
  onMount(() => {
    if (fresh) {
      field?.focus();
      field?.select();
    }
    return () => {
      disposed = true;
      if (typing !== undefined) void commit();
      appearance.previewTheme(null);
    };
  });

  const closing = (count: number) =>
    count === 0
      ? m.space_delete_body_none()
      : count === 1
        ? m.space_delete_body_one()
        : m.space_delete_body_many({ count: String(count) });
</script>

<div class="editor" data-space-hue={color}>
  <form class="editor-form" aria-label={m.space_edit_title()} onsubmit={done}>
    <div class="editor-body" inert={confirming}>
      <input
        bind:this={field}
        class="editor-name"
        value={name}
        oninput={(event) => typeName(event.currentTarget.value)}
        maxlength={48}
        placeholder={named}
        aria-label={m.space_name()}
        spellcheck="false"
        autocomplete="off"
      />

      <SpaceLookFields
        {icon}
        {color}
        onicon={(next) => change(() => (icon = next))}
        oncolor={(hue) => change(() => (color = hue))}
      />

      <div class="group" role="radiogroup" aria-labelledby="space-theme-label">
        <div class="group-head">
          <span id="space-theme-label">{m.space_theme()}</span>
          <span class="group-value">{themeName}</span>
        </div>
        <div class="themes">
          <button
            type="button"
            role="radio"
            class="theme theme-none"
            aria-checked={chosen === null}
            title={m.space_theme_follows()}
            aria-label={m.space_theme_none()}
            onclick={() => change(() => (chosen = null))}
          >
            <Icon icon={UnavailableIcon} size={14} strokeWidth={1.6} />
          </button>
          {#snippet chip(label: string, value: SpaceThemeView, seeds: palette.Seeds)}
            <button
              type="button"
              role="radio"
              class="theme"
              aria-checked={same(chosen, value)}
              title={label}
              aria-label={label}
              style:--chip-bg={seeds.bg}
              style:--chip-fg={seeds.fg}
              style:--chip-accent={seeds.accent}
              onclick={() => change(() => (chosen = value))}
            >
              <span class="theme-swatch"><i></i></span>
              {#if same(chosen, value)}<span class="theme-tick">
                  <Icon icon={Tick02Icon} size={9} strokeWidth={2.8} />
                </span>{/if}
            </button>
          {/snippet}
          {#each palette.presets as entry (entry.id)}
            {@render chip(entry.name, { kind: "preset", id: entry.id }, entry[mode()])}
          {/each}
          {#if customSeeds}{const spec = $derived(
              palette.parseTheme(customSeeds),
            )}{#if spec}{@render chip(
                m.space_theme_custom(),
                { kind: "custom", seeds: customSeeds },
                spec[mode()],
              )}{/if}{/if}
        </div>
      </div>

      {#if offersSignIns}
        <div class="group">
          <label class="group-head" for={`${uid}-sign-ins`}>{m.sign_ins_label()}</label>
          <select
            bind:this={picker}
            id={`${uid}-sign-ins`}
            class="editor-select"
            aria-describedby={signIns !== null || naming ? `${uid}-sign-ins-help` : undefined}
            onchange={(event) => pickSignIns(event.currentTarget.value)}
          >
            <option value="" selected={signIns === null}>{m.sign_ins_main()}</option>
            {#each sets as set (set.id)}
              <option value={set.id} selected={signIns === set.id}>{set.name}</option>
            {/each}
            <option value={NEW_SIGN_INS}>{m.sign_ins_new()}</option>
          </select>
          {#if naming}
            <div class="sign-ins-new">
              <input
                bind:this={nameField}
                bind:value={newName}
                class="editor-name sign-ins-name"
                maxlength={48}
                aria-label={m.sign_ins_new_name()}
                placeholder={m.sign_ins_new_placeholder()}
                spellcheck="false"
                autocomplete="off"
                onkeydown={(event) => {
                  if (event.key !== "Enter" || event.isComposing) return;
                  event.preventDefault();
                  addSignIns();
                }}
              />
              <Button size="compact" variant="ghost" onclick={stopNaming}>
                {m.sign_ins_cancel()}
              </Button>
              <Button size="compact" variant="secondary" onclick={addSignIns}>
                {m.sign_ins_add()}
              </Button>
            </div>
          {/if}
          {#if signIns !== null || naming}
            <p id={`${uid}-sign-ins-help`} class="group-help">{m.sign_ins_help()}</p>
          {/if}
        </div>
      {/if}

      {#if protection.length > 0}
        <RoomPrivacy
          space={id}
          rows={protection}
          pages={live?.tabs ?? 0}
          {sharing}
          linked={devices.shares(owner)}
          bind:asking={forgetAsking}
        />
      {/if}

      {#if !privateWindow}<AgentWorkFields space={id} {fresh} />{/if}

      {#if failed}<p class="editor-error" role="alert">{m.space_save_failed()}</p>{/if}
    </div>

    {#if confirming}
      <div
        class="editor-foot confirm"
        role="alertdialog"
        aria-label={m.space_delete_title({ name: named })}
      >
        <div class="confirm-text">
          <p class="confirm-title">{m.space_delete_title({ name: named })}</p>
          <p class="confirm-body">{closing(space.tabs)}</p>
          {#if devices.shares(owner)}<p class="confirm-body">{devicesCopy.spaceSpreads}</p>{/if}
          {#if deleteFailed}<p class="editor-error" role="alert">{m.panel_action_failed()}</p>{/if}
        </div>
        <div class="editor-actions">
          <Button
            size="compact"
            variant="secondary"
            disabled={deleting}
            onclick={() => (confirming = false)}
          >
            {m.space_cancel()}
          </Button>
          <Button
            size="compact"
            variant="danger"
            disabled={sending}
            pending={deleting}
            onclick={remove}
          >
            {m.space_delete_confirm()}
          </Button>
        </div>
      </div>
    {:else}
      <div class="editor-foot editor-actions">
        {#if deletable}<Button
            size="compact"
            variant="ghost"
            class="editor-delete"
            disabled={finishing}
            onclick={() => {
              if (typing !== undefined) void commit();
              deleteFailed = false;
              confirming = true;
            }}
          >
            {m.space_delete()}
          </Button>{/if}
        <Button size="compact" variant="primary" type="submit" pending={finishing}>
          {m.space_done()}
        </Button>
      </div>
    {/if}
  </form>
</div>

<style>
  .editor {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    animation: editor-in var(--motion-base) var(--ease-out);
  }

  .editor-form {
    display: contents;
  }

  .editor-body {
    display: flex;
    flex-direction: column;
    gap: 14px;
    min-height: 0;
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: 12px 12px 4px;
  }

  .editor-name {
    min-width: 0;
    height: 32px;
    padding-inline: 10px;
    border: 0;
    border-radius: var(--radius-inset);
    background: var(--row-hover);
    box-shadow: var(--row-rim);
    color: var(--color-text);
    font: inherit;
    font-size: var(--text-body);
    font-weight: 550;
    outline: none;
    transition:
      background-color var(--motion-fast) var(--ease-out),
      box-shadow var(--motion-fast) var(--ease-out);
  }

  .editor-name:focus {
    background: var(--row-active);
    box-shadow: var(--shadow-field-focus);
  }

  .editor-name::placeholder {
    color: var(--color-faint);
  }

  .group {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }

  .group-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-height: 20px;
    padding-inline: 2px;
    color: var(--color-faint);
    font-size: var(--text-caption);
    font-weight: 550;
    letter-spacing: 0.01em;
  }

  .group-value {
    overflow: hidden;
    color: var(--color-muted);
    font-weight: 450;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .themes {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(20px, 1fr));
    gap: 6px 4px;
    justify-items: center;
  }

  .theme {
    position: relative;
    display: grid;
    width: 20px;
    height: 20px;
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: transparent;
    outline: 1.5px solid transparent;
    outline-offset: 2px;
    place-items: center;
    transition: outline-color var(--motion-fast) var(--ease-out);
  }

  .theme-none {
    box-shadow: inset 0 0 0 1px var(--color-border);
    color: var(--color-faint);
  }

  /* The theme's ground with its accent rising in the corner: what the window
     will be, at the size of a fingertip. */
  .theme-swatch {
    position: relative;
    width: 100%;
    height: 100%;
    overflow: hidden;
    border-radius: 50%;
    background: var(--chip-bg);
    box-shadow: inset 0 0 0 1px color-mix(in oklab, var(--chip-fg) 16%, transparent);
    transition: scale var(--motion-fast) var(--ease-spring);
  }

  .theme-swatch i {
    position: absolute;
    width: 55%;
    height: 55%;
    border-radius: 50%;
    background: var(--chip-accent);
    inset-block-end: -12%;
    inset-inline-end: -12%;
  }

  .theme:hover .theme-swatch {
    scale: 1.08;
  }

  .theme[aria-checked="true"] {
    outline-color: var(--color-text);
  }

  .theme-none[aria-checked="true"] {
    color: var(--color-text);
  }

  .theme:focus-visible {
    outline-color: var(--color-text);
  }

  .theme-tick {
    position: absolute;
    display: grid;
    width: 12px;
    height: 12px;
    border-radius: 50%;
    background: var(--chip-fg);
    color: var(--chip-bg);
    place-items: center;
  }

  .editor-error {
    color: var(--color-danger);
    font-size: var(--text-label);
  }

  .editor-select {
    min-width: 0;
    min-height: 32px;
    padding-inline: 8px;
    border: 0;
    border-radius: var(--radius-inset);
    background: var(--row-hover);
    box-shadow: var(--row-rim);
    color: var(--color-text);
    font: inherit;
    font-size: var(--text-body);
  }

  .editor-select:focus-visible {
    box-shadow: var(--shadow-field-focus);
    outline: none;
  }

  .sign-ins-new {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }

  .sign-ins-name {
    flex: 1 1 120px;
  }

  .group-help {
    padding-inline: 2px;
    color: var(--color-muted);
    font-size: var(--text-caption);
    line-height: 1.45;
  }

  .editor-foot {
    flex: none;
    padding: 10px 12px 12px;
  }

  .editor-actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 6px;
  }

  .editor-actions :global(.editor-delete) {
    margin-inline-end: auto;
    color: var(--color-danger);
  }

  .confirm {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin: 4px 8px 8px;
    padding: 10px;
    border-radius: var(--radius-inset);
    background: color-mix(in oklab, var(--color-danger) 10%, transparent);
  }

  .confirm-title {
    color: var(--color-text);
    font-size: var(--text-body);
    font-weight: 600;
  }

  .confirm-body {
    color: var(--color-muted);
    font-size: var(--text-label);
    line-height: 16px;
  }

  @keyframes editor-in {
    from {
      opacity: 0;
      translate: 6px 0;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .editor {
      animation: none;
    }

    .theme-swatch {
      transition: none;
    }
  }

  @media (forced-colors: active) {
    .theme[aria-checked="true"] {
      outline-color: Highlight;
    }
  }
</style>
