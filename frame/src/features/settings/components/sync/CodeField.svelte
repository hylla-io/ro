<script lang="ts">
  import * as m from "$shared/i18n/messages";
  import TextArea from "$shared/ui/TextArea";

  let {
    value = $bindable(""),
    label,
    error = $bindable(null),
  }: {
    value?: string;
    label: string;
    /** Why the code did nothing; typing clears it. */
    error?: string | null;
  } = $props();

  let field = $state<HTMLElement | undefined>();

  export function focus() {
    field?.querySelector("textarea")?.focus();
  }

  /** The whole code shows, on two lines; Enter still sends it. */
  function enter(event: KeyboardEvent & { currentTarget: HTMLTextAreaElement }) {
    if (event.key !== "Enter" || event.isComposing) return;
    event.preventDefault();
    event.currentTarget.form?.requestSubmit();
  }
</script>

<div bind:this={field}>
  <TextArea
    {label}
    hint={m.sync_recovery_field_hint()}
    error={error ?? undefined}
    bind:value
    rows={2}
    autocomplete="off"
    autocapitalize="off"
    autocorrect="off"
    spellcheck="false"
    onkeydown={enter}
    oninput={() => (error = null)}
  />
  <!-- Always here, so the reason is heard when it comes. -->
  <p class="sr-only" role="alert">{error ?? ""}</p>
</div>

<style>
  div :global(textarea.ui-input) {
    min-height: 62px;
    font-family: var(--font-mono);
  }
</style>
