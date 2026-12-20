<!--
  Report a fault or suggest a feature, from Settings. The form loads when
  the sheet opens; the device facts are read here and sent nowhere. Cancel
  or Done goes back to Settings and keeps nothing.
-->
<script lang="ts">
  import { deviceText, loadReportForm, type ReportKind } from "$features/report/mobile";
  import type { MobileController } from "../controller.svelte";
  import { copy } from "../copy";
  import Sheet from "./Sheet.svelte";

  let { app, wide, kind }: { app: MobileController; wide: boolean; kind: ReportKind } = $props();

  type Form = Awaited<ReturnType<typeof loadReportForm>>["default"];
  let Form = $state.raw<Form | null>(null);
  let failed = $state(false);
  let device = $state<string | null | undefined>(undefined);

  $effect(() => {
    let live = true;
    void loadReportForm().then(
      (module) => {
        if (live) Form = module.default;
      },
      () => {
        if (live) failed = true;
      },
    );
    void app.reportDevice().then((facts) => {
      if (live) device = facts ? deviceText(facts) : null;
    });
    return () => {
      live = false;
    };
  });
</script>

<Sheet
  title={kind === "fault" ? copy.reportFaultTitle : copy.suggestFeatureTitle}
  {wide}
  onclose={() => app.close()}
>
  <div class="report">
    {#if Form}
      <Form
        {kind}
        words={copy.report}
        {device}
        touch
        autofocus
        onopen={(url: string) => void app.sendReport(url)}
        oncancel={() => app.close()}
      />
    {:else if failed}
      <p role="alert">{copy.failed}</p>
    {/if}
  </div>
</Sheet>

<style>
  .report {
    /* Touch metrics for the shared controls drawn here. */
    --control-height: 2.75rem;
    --control-regular: 2.75rem;
    --field-height: 2.75rem;
    --control-inset: 16px;
    --text-label: 0.9375rem;
    --text-body: 1rem;

    padding: 8px 20px max(24px, env(safe-area-inset-bottom));
  }

  p {
    margin: 0;
    color: var(--color-danger);
  }
</style>
