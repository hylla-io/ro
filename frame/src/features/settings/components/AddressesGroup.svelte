<script lang="ts">
  import { onMount, tick } from "svelte";
  import { preferences } from "$domain/preferences";
  import { tabs } from "$domain/tabs";
  import { commands } from "$shared/ipc/bindings";
  import type { ContactChoiceView } from "$shared/ipc/bindings";
  import * as m from "$shared/i18n/messages";
  import { getLocale } from "$shared/i18n/runtime";
  import Button from "$shared/ui/Button";
  import Field from "$shared/ui/Field";
  import LiveText from "$shared/ui/LiveText";
  import Select from "$shared/ui/Select";
  import SettingsGroup from "$shared/ui/SettingsGroup";
  import SettingsRow from "$shared/ui/SettingsRow";
  import Switch from "$shared/ui/Switch";
  import TextArea from "$shared/ui/TextArea";
  import * as addresses from "../lib/addresses";

  // Settings > Privacy & security > Addresses (Mac). What is kept is one
  // local setting that native checks on every write; contacts are asked for
  // only when the person chooses to use one, and only their identifier is
  // kept.
  const INHERIT = "inherit";
  // Every part a person can type, empty, so each field binds to a string.
  const BLANK = {
    given: "",
    family: "",
    street: "",
    city: "",
    region: "",
    postal_code: "",
    country_code: "",
    email: "",
    phone: "",
  };
  const NO_DEFAULT = "none";

  const book = $derived(addresses.read(preferences.value(addresses.BOOK_KEY)));
  const offered = $derived(preferences.value(addresses.OFFER_KEY) !== "false");
  const busy = $derived(preferences.saving());

  let missing = $state<string[]>([]);
  let status = $state("");
  let editing = $state<{
    id: string | null;
    label: string;
    card: typeof BLANK & addresses.Card;
  } | null>(null);
  let labelError = $state("");
  let finding = $state(false);
  let query = $state("");
  let found = $state<ContactChoiceView[] | null>(null);
  let editor = $state<HTMLElement | null>(null);
  let finder = $state<HTMLElement | null>(null);
  let opener: HTMLElement | null = null;

  const save = (next: addresses.Book) => preferences.set(addresses.BOOK_KEY, addresses.write(next));

  async function check() {
    const refs = addresses.contactRefs(book);
    missing = refs.length > 0 ? await commands.addressesContactsMissing(refs).catch(() => []) : [];
  }
  onMount(() => void check());

  const sourceText = (identity: addresses.Identity) => {
    const source = identity.source;
    if (source.kind === "typed") return m.addresses_typed();
    const ref = source.kind === "me" ? "me" : source.contact;
    if (missing.includes(ref)) return m.addresses_missing();
    return source.kind === "me" ? m.addresses_me() : m.addresses_contact();
  };

  async function focusFirst(within: () => HTMLElement | null) {
    await tick();
    within()?.querySelector<HTMLElement>("input, textarea")?.focus();
  }

  // The button that opened a form gets focus back when it closes. A click
  // does not focus a button in WebKit, so it is named, not looked up.
  function remember(from: EventTarget | null) {
    opener = from instanceof HTMLElement ? from : null;
  }

  function close() {
    editing = null;
    finding = false;
    found = null;
    query = "";
    labelError = "";
    opener?.focus();
    opener = null;
  }

  function startTyping(from: EventTarget | null, identity?: addresses.Identity) {
    remember(from);
    finding = false;
    labelError = "";
    const card = identity?.source.kind === "typed" ? identity.source.card : {};
    editing = {
      id: identity?.source.kind === "typed" ? identity.id : null,
      label: identity?.source.kind === "typed" ? identity.label : "",
      card: { ...BLANK, ...card },
    };
    void focusFirst(() => editor);
  }

  async function saveTyped(event: SubmitEvent) {
    event.preventDefault();
    if (!editing) return;
    const label = editing.label.trim().slice(0, addresses.MAX_LABEL);
    if (!label) {
      labelError = m.addresses_label_needed();
      return;
    }
    const code = editing.card.country_code ?? "";
    const card = { ...editing.card, country: addresses.countryName(code) };
    const identity: addresses.Identity = {
      id: editing.id ?? addresses.newId(),
      label,
      source: { kind: "typed", card: addresses.trimmed(card) },
    };
    const next = editing.id ? addresses.replace(book, identity) : addresses.add(book, identity);
    await save(next);
    status = m.addresses_saved();
    close();
  }

  // Asks for Contacts only now, the first time the person chooses a card.
  async function contactsAllowed(): Promise<boolean> {
    let access = await commands.addressesContactsAccess();
    if (access === "not_asked") access = await commands.addressesContactsRequest();
    if (access !== "allowed") status = m.addresses_contacts_refused();
    return access === "allowed";
  }

  async function useMyCard() {
    if (!(await contactsAllowed())) return;
    await save(
      addresses.add(book, {
        id: addresses.newId(),
        label: m.addresses_my_card_label(),
        source: { kind: "me" },
      }),
    );
    status = m.addresses_saved();
    void check();
  }

  async function startFinding(from: EventTarget | null) {
    remember(from);
    if (!(await contactsAllowed())) return;
    editing = null;
    finding = true;
    found = null;
    void focusFirst(() => finder);
  }

  async function find(event: SubmitEvent) {
    event.preventDefault();
    const list = await commands.addressesContactsFind(query.trim()).catch(() => []);
    found = list;
    status =
      list.length === 0
        ? m.addresses_found_none()
        : m.addresses_found_count({ count: list.length });
  }

  async function choose(contact: ContactChoiceView) {
    await save(
      addresses.add(book, {
        id: addresses.newId(),
        label: contact.name.slice(0, addresses.MAX_LABEL),
        source: { kind: "contact", contact: contact.id },
      }),
    );
    status = m.addresses_saved();
    close();
    void check();
  }

  async function removeIdentity(identity: addresses.Identity) {
    await save(addresses.remove(book, identity.id));
    status = m.addresses_removed({ label: identity.label });
  }

  const countries = $derived.by(() => {
    let names: Intl.DisplayNames | null = null;
    try {
      names = new Intl.DisplayNames([getLocale() as string], { type: "region" });
    } catch {
      names = null;
    }
    const list = addresses.COUNTRIES.map((code) => ({
      value: code,
      label: names?.of(code) ?? code,
    }));
    list.sort((a, b) => a.label.localeCompare(b.label));
    return [{ value: "", label: m.addresses_country_none() }, ...list];
  });

  const identityOptions = $derived(
    book.identities.map((identity) => ({ value: identity.id, label: identity.label })),
  );

  const strictOf = (space: { protection: { option: string; on: boolean }[] }) =>
    space.protection.some((row) => row.option === "strict" && row.on);

  function roomOptions(strict: boolean) {
    return [
      {
        value: INHERIT,
        label: strict ? m.addresses_room_inherit_strict() : m.addresses_room_inherit(),
      },
      ...(strict ? [{ value: addresses.APP, label: m.addresses_room_app() }] : []),
      { value: addresses.NONE, label: m.addresses_none() },
      ...identityOptions,
    ];
  }

  function roomValue(room: string, strict: boolean) {
    const choice = book.rooms?.[room] ?? "";
    if (!choice || (choice === addresses.APP && !strict)) return INHERIT;
    return choice;
  }
</script>

<svelte:window
  onkeydown={(event) => {
    const inside = (form: HTMLElement | null) =>
      event.target instanceof Node && form?.contains(event.target) === true;
    if (event.key === "Escape" && (inside(editor) || inside(finder))) {
      event.preventDefault();
      close();
    }
  }}
/>

<SettingsGroup title={m.addresses_group()} description={m.addresses_group_help()}>
  <SettingsRow
    settingId={addresses.OFFER_KEY}
    title={m.addresses_offer()}
    description={m.addresses_offer_help()}
  >
    <Switch
      label={m.addresses_offer()}
      labelHidden
      checked={offered}
      disabled={busy}
      onchange={(on) => void preferences.set(addresses.OFFER_KEY, String(on))}
    />
  </SettingsRow>
  {#each book.identities as identity (identity.id)}
    <SettingsRow title={identity.label} description={sourceText(identity)}>
      <div class="actions">
        {#if identity.source.kind === "typed"}
          <Button
            size="compact"
            aria-label={m.addresses_edit({ label: identity.label })}
            disabled={busy}
            onclick={(event) => startTyping(event.currentTarget, identity)}
          >
            {m.addresses_edit_short()}
          </Button>
        {/if}
        <Button
          size="compact"
          variant="ghost"
          aria-label={m.addresses_remove({ label: identity.label })}
          disabled={busy}
          onclick={() => void removeIdentity(identity)}
        >
          {m.addresses_remove_short()}
        </Button>
      </div>
    </SettingsRow>
  {/each}
  <SettingsRow
    title={m.addresses_add()}
    description={addresses.full(book) ? m.addresses_full() : m.addresses_add_help()}
  >
    <div class="actions">
      <Button
        size="compact"
        disabled={busy || addresses.full(book)}
        onclick={(event) => startTyping(event.currentTarget)}
      >
        {m.addresses_type()}
      </Button>
      <Button
        size="compact"
        disabled={busy || addresses.full(book)}
        onclick={() => void useMyCard()}
      >
        {m.addresses_use_me()}
      </Button>
      <Button
        size="compact"
        disabled={busy || addresses.full(book)}
        onclick={(event) => void startFinding(event.currentTarget)}
      >
        {m.addresses_use_contact()}
      </Button>
    </div>
  </SettingsRow>
  {#if editing}
    <form
      class="editor"
      bind:this={editor}
      aria-label={editing.id ? m.addresses_editing() : m.addresses_new()}
      onsubmit={saveTyped}
    >
      <Field
        label={m.addresses_label()}
        hint={m.addresses_label_hint()}
        error={labelError}
        maxlength={addresses.MAX_LABEL}
        bind:value={editing.label}
      />
      <div class="pair">
        <Field
          label={m.addresses_given()}
          autocomplete="off"
          maxlength={addresses.MAX_TEXT}
          bind:value={editing.card.given}
        />
        <Field
          label={m.addresses_family()}
          autocomplete="off"
          maxlength={addresses.MAX_TEXT}
          bind:value={editing.card.family}
        />
      </div>
      <TextArea
        label={m.addresses_street()}
        hint={m.addresses_street_hint()}
        autocomplete="off"
        maxlength={addresses.MAX_TEXT}
        bind:value={editing.card.street}
      />
      <div class="pair">
        <Field
          label={m.addresses_city()}
          autocomplete="off"
          maxlength={addresses.MAX_TEXT}
          bind:value={editing.card.city}
        />
        <Field
          label={m.addresses_region()}
          autocomplete="off"
          maxlength={addresses.MAX_TEXT}
          bind:value={editing.card.region}
        />
      </div>
      <div class="pair">
        <Field
          label={m.addresses_postal()}
          autocomplete="off"
          maxlength={addresses.MAX_TEXT}
          bind:value={editing.card.postal_code}
        />
        <Select
          label={m.addresses_country()}
          options={countries}
          value={editing.card.country_code ?? ""}
          onchange={(code) => {
            if (editing) editing.card.country_code = code;
          }}
        />
      </div>
      <div class="pair">
        <Field
          label={m.addresses_email()}
          type="email"
          autocomplete="off"
          maxlength={addresses.MAX_TEXT}
          bind:value={editing.card.email}
        />
        <Field
          label={m.addresses_phone()}
          hint={m.addresses_phone_hint()}
          type="tel"
          autocomplete="off"
          maxlength={addresses.MAX_TEXT}
          bind:value={editing.card.phone}
        />
      </div>
      <div class="actions end">
        <Button size="compact" variant="ghost" onclick={close}>{m.addresses_cancel()}</Button>
        <Button size="compact" variant="primary" type="submit" disabled={busy}>
          {m.addresses_save()}
        </Button>
      </div>
    </form>
  {/if}
  {#if finding}
    <form class="editor" bind:this={finder} aria-label={m.addresses_use_contact()} onsubmit={find}>
      <div class="pair search">
        <Field label={m.addresses_find()} type="search" autocomplete="off" bind:value={query} />
        <Button size="compact" type="submit" disabled={!query.trim()}>
          {m.addresses_find_go()}
        </Button>
      </div>
      {#if found && found.length > 0}
        <ul class="found" aria-label={m.addresses_find()}>
          {#each found as contact (contact.id)}
            <li>
              <Button size="compact" variant="ghost" onclick={() => void choose(contact)}>
                {contact.name}
              </Button>
            </li>
          {/each}
        </ul>
      {/if}
      <div class="actions end">
        <Button size="compact" variant="ghost" onclick={close}>{m.addresses_cancel()}</Button>
      </div>
    </form>
  {/if}
  <SettingsRow title={m.addresses_default()} description={m.addresses_default_help()}>
    <Select
      label={m.addresses_default()}
      labelHidden
      disabled={busy || book.identities.length === 0}
      value={book.default ?? NO_DEFAULT}
      options={[{ value: NO_DEFAULT, label: m.addresses_none() }, ...identityOptions]}
      onchange={(id) => void save(addresses.setDefault(book, id === NO_DEFAULT ? "" : id))}
    />
  </SettingsRow>
</SettingsGroup>
{#if book.identities.length > 0 && tabs.spaces().length > 0}
  <SettingsGroup title={m.addresses_rooms()} description={m.addresses_rooms_help()}>
    {#each tabs.spaces() as space (space.id)}
      {const strict = $derived(strictOf(space))}
      <SettingsRow
        title={space.name}
        description={strict ? m.addresses_room_strict_help() : undefined}
      >
        <Select
          label={m.addresses_room_label({ room: space.name })}
          labelHidden
          disabled={busy}
          value={roomValue(space.id, strict)}
          options={roomOptions(strict)}
          onchange={(choice) =>
            void save(addresses.setRoom(book, space.id, choice === INHERIT ? "" : choice))}
        />
      </SettingsRow>
    {/each}
  </SettingsGroup>
{/if}
<p class="sr-only" role="status" aria-live="polite">
  {#key status}<LiveText text={status} />{/key}
</p>

<style>
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    justify-content: flex-end;
  }

  .end {
    margin-top: 4px;
  }

  .editor {
    display: grid;
    gap: 12px;
    padding: 14px 18px;
  }

  .pair {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
    gap: 12px;
    align-items: end;
  }

  .search {
    grid-template-columns: 1fr auto;
  }

  .found {
    display: grid;
    gap: 2px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
</style>
