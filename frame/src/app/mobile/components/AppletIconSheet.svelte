<script lang="ts">
  import type { MobileController } from "../controller.svelte";
  import { copy } from "../copy";
  import type { AppletIconChoice, SpaceIcon } from "../ipc";
  import { hueOf } from "../model/spaces";
  import AppletMark from "./AppletMark.svelte";
  import LookPicker from "./LookPicker.svelte";
  import Sheet from "./Sheet.svelte";

  let { app, wide }: { app: MobileController; wide: boolean } = $props();

  const uid = $props.id();
  const applet = $derived(app.applets.find((each) => each.name === app.editingApplet) ?? null);
  const name = $derived(app.editingApplet ?? "");
  // svelte-ignore state_referenced_locally
  let color = $state(hueOf(applet?.iconChoice ?? {}));
  // svelte-ignore state_referenced_locally
  let icon = $state<SpaceIcon | null>(applet?.iconChoice?.icon ?? null);
  let saving = $state(false);
  const choice = $derived<AppletIconChoice>({ icon, color });
  const image = $derived(app.appletIcon(name));

  async function save(picked: AppletIconChoice | null) {
    if (saving) return;
    saving = true;
    try {
      await app.saveAppletIcon(picked);
    } finally {
      saving = false;
    }
  }
</script>

<Sheet title={copy.appletIconTitle} {wide} onclose={() => app.close()}>
  <form
    class="applet-icon"
    id={`${uid}-form`}
    onsubmit={(event) => {
      event.preventDefault();
      void save(choice);
    }}
  >
    <div class="preview" aria-hidden="true">
      <AppletMark applet={{ name, iconChoice: choice }} {image} size={28} />
    </div>
    <p class="name">{name}</p>

    <LookPicker bind:color bind:icon noneLabel={copy.appletOwnMark} />

    <div class="own">
      <button
        type="button"
        class="plain"
        aria-describedby={`${uid}-own`}
        disabled={saving}
        onclick={() => void save(null)}
      >
        {copy.appletOwnIcon}
      </button>
      <p id={`${uid}-own`}>{copy.appletOwnIconHelp(name)}</p>
    </div>
  </form>

  {#snippet footer()}
    <button type="button" class="action" onclick={() => app.close()}>{copy.cancel}</button>
    <button type="submit" form={`${uid}-form`} class="action primary" disabled={saving}>
      {copy.save}
    </button>
  {/snippet}
</Sheet>

<style>
  .applet-icon {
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

  .name {
    margin: -8px 0 0;
    color: var(--color-text);
    font-size: 1rem;
    font-weight: 650;
    text-align: center;
  }

  .own {
    display: grid;
    gap: 6px;
  }

  .own p {
    margin: 0;
    color: var(--color-muted);
    font-size: 0.8125rem;
    line-height: 1.45;
  }

  .plain {
    justify-self: start;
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
