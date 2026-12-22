<script lang="ts">
  import { ArrowDown01Icon } from "@hugeicons/core-free-icons";
  import Icon from "$shared/ui/Icon";
  import Switch from "$shared/ui/Switch";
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

  // Forget when ro closes is a switch that asks before it turns on; the
  // pick waits for Save like the rest.
  const FORGET: ProtectionOption = "forget_on_quit";
  let asking = $state(false);
  let forgetBox = $state<HTMLElement>();
  let cancelButton = $state<HTMLButtonElement>();
  /** The other rooms on the same sign-ins: one store forgets for them all. */
  const sharing = $derived(
    space
      ? app.library.spaces
          .filter((each) => each.id !== space.id && (each.login ?? null) === (space.login ?? null))
          .map((each) => each.name)
      : [],
  );
  /** Another room on the same sign-ins already forgets. */
  const sharedForgets = $derived(
    !!space &&
      app.library.spaces.some(
        (each) =>
          each.id !== space.id &&
          (each.login ?? null) === (space.login ?? null) &&
          each.protection?.forget_on_quit === "on",
      ),
  );

  function flipForget(on: boolean) {
    if (on) {
      asking = true;
      queueMicrotask(() => cancelButton?.focus());
    } else {
      pick(FORGET, "inherit");
      note = "";
    }
  }

  function answerForget(yes: boolean) {
    asking = false;
    if (yes) {
      pick(FORGET, "on");
      note = copy.forgetChosen;
    }
    queueMicrotask(() => forgetBox?.querySelector<HTMLElement>('[role="switch"]')?.focus());
  }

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
      {#if row.option === FORGET}
        <div class="field toggle" data-option={row.option} bind:this={forgetBox}>
          <Switch
            label={row.label}
            description={sharedForgets && row.choice !== "on" ? copy.forgetShared : copy.forgetHelp}
            checked={row.choice === "on"}
            disabled={asking}
            onchange={flipForget}
          />
        </div>
        {#if asking}
          <div
            class="ask"
            role="alertdialog"
            tabindex="-1"
            onkeydown={(event) => {
              // The question takes Escape before the sheet does.
              if (event.key !== "Escape") return;
              event.preventDefault();
              event.stopPropagation();
              answerForget(false);
            }}
            aria-labelledby={`${uid}-forget-title`}
            aria-describedby={`${uid}-forget-body`}
          >
            <p class="ask-title" id={`${uid}-forget-title`}>{copy.forgetAskTitle}</p>
            <div id={`${uid}-forget-body`}>
              <p class="help">{copy.forgetAskBody}</p>
              {#if sharing.length}<p class="help">{copy.forgetAskShared(sharing)}</p>{/if}
              <p class="help">{copy.forgetAskTabs}</p>
            </div>
            <div class="manage">
              <button
                bind:this={cancelButton}
                type="button"
                class="plain"
                onclick={() => answerForget(false)}
              >
                {copy.cancel}
              </button>
              <button type="button" class="plain" onclick={() => answerForget(true)}>
                {copy.forgetAskConfirm}
              </button>
            </div>
          </div>
        {/if}
      {:else}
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
            <span class="chevron" aria-hidden="true">
              <Icon icon={ArrowDown01Icon} size={16} />
            </span>
          </div>
          {#if row.forced}
            <p class="help" id={`${uid}-${row.option}-why`}>{copy.protectionStrictReason}</p>
          {/if}
        </div>
      {/if}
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

  .toggle {
    display: flex;
    align-items: center;
    min-height: 44px;
  }

  .ask {
    display: grid;
    gap: 8px;
    padding: 12px;
    border-radius: var(--radius-control);
    background: var(--color-field);
  }

  .ask-title {
    margin: 0;
    color: var(--color-text);
    font-size: 0.9375rem;
    font-weight: 600;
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
