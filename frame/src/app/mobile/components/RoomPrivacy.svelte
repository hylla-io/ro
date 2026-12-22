<script lang="ts">
  import { ArrowDown01Icon } from "@hugeicons/core-free-icons";
  import Icon from "$shared/ui/Icon";
  import type { MobileController } from "../controller.svelte";
  import { copy } from "../copy";
  import type { ProtectionChoice, ProtectionOption, RoomProtection, SpaceView } from "../ipc";
  import { heldWording, privacyRows } from "../model/protection";

  /*
   * A room's privacy rows in the room sheet: one labelled picker for each
   * option the Mac takes, the first choice naming the app setting. Rows
   * strict turns on read "On (strict)" and cannot change. The picks stay
   * here until the sheet is saved. After a Mac stopped sending them, the
   * room says what this device keeps, with a way to let it go.
   */
  let {
    app,
    space,
    choices = $bindable(),
  }: { app: MobileController; space: SpaceView | null; choices: RoomProtection } = $props();

  const uid = $props.id();
  const rows = $derived(privacyRows(app.library, app.state.settings, choices));
  const held = $derived(space ? heldWording(space) : null);
  /** Said once the person's pick makes strict turn other rows on. */
  let note = $state("");

  function pick(option: ProtectionOption, value: string) {
    choices = { ...choices, [option]: value as ProtectionChoice };
    if (option !== "strict") return;
    const forced = privacyRows(app.library, app.state.settings, choices).some((row) => row.forced);
    note = forced ? copy.protectionStrictCovers : "";
  }
</script>

{#if rows.length || held}
  <section class="privacy" aria-labelledby={`${uid}-title`}>
    <h3 id={`${uid}-title`}>{copy.privacy}</h3>
    {#if rows.length}
      <p class="help" id={`${uid}-help`}>{copy.roomPrivacyHelp}</p>
    {/if}
    {#each rows as row (row.option)}
      <div class="field" data-option={row.option}>
        <label for={`${uid}-${row.option}`}>{row.label}</label>
        <div class="select">
          {#if row.forced}
            <select
              id={`${uid}-${row.option}`}
              disabled
              aria-describedby={`${uid}-${row.option}-why`}
            >
              <option value="on" selected>{copy.protectionStrictOn}</option>
            </select>
          {:else}
            <select
              id={`${uid}-${row.option}`}
              aria-describedby={`${uid}-help`}
              onchange={(event) => pick(row.option, event.currentTarget.value)}
            >
              <option value="inherit" selected={row.choice === "inherit"}>
                {copy.protectionAppSetting(row.appDefault)}
              </option>
              <option value="on" selected={row.choice === "on"}>{copy.protectionOn}</option>
              <option value="off" selected={row.choice === "off"}>{copy.protectionOff}</option>
            </select>
          {/if}
          <span class="chevron" aria-hidden="true"><Icon icon={ArrowDown01Icon} size={16} /></span>
        </div>
        {#if row.forced}
          <p class="help" id={`${uid}-${row.option}-why`}>{copy.protectionStrictReason}</p>
        {/if}
      </div>
    {/each}
    {#if held && space}
      <p class="help" id={`${uid}-held`}>{held}</p>
      <div class="manage">
        <button
          type="button"
          class="plain"
          aria-describedby={`${uid}-held`}
          onclick={() => app.askUseAppProtection(space.id)}
        >
          {copy.useAppProtection}
        </button>
      </div>
    {/if}
    <p class="sr-only" role="status">{note}</p>
  </section>
{/if}

<style>
  .privacy {
    display: grid;
    gap: 12px;
  }

  h3 {
    margin: 0;
    color: var(--color-text);
    font-size: 0.9375rem;
    font-weight: 600;
  }

  .field {
    display: grid;
    gap: 6px;
    color: var(--color-muted);
    font-size: 0.8125rem;
    font-weight: 600;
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

  select {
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

  select:disabled {
    color: var(--color-muted);
  }

  select:focus-visible {
    outline: none;
    box-shadow: var(--shadow-field-focus);
  }

  .help {
    margin: 0;
    color: var(--color-muted);
    font-size: 0.8125rem;
    font-weight: 450;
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
</style>
