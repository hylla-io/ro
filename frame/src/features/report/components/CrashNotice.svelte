<!--
  Once after a crash: a calm card at the foot of the column, never a modal.
  Native has already marked this crash as told, so Dismiss keeps nothing.
-->
<script lang="ts">
  import { Cancel01Icon, Mail01Icon } from "@hugeicons/core-free-icons";
  import * as m from "$shared/i18n/messages";
  import SidebarCard from "$shared/ui/SidebarCard";
  import * as request from "../lib/request.svelte";
</script>

{#if request.crashNotice()}
  <div class="crash-notice">
    <SidebarCard
      title={m.report_crash_notice()}
      actions={[
        {
          label: m.report_crash_report(),
          icon: Mail01Icon,
          onclick: () => {
            request.dismissCrashNotice();
            request.ask("fault");
          },
        },
        {
          label: m.report_crash_dismiss(),
          icon: Cancel01Icon,
          onclick: request.dismissCrashNotice,
        },
      ]}
    />
  </div>
{/if}

<style>
  .crash-notice {
    flex: none;
    margin: 6px var(--sidebar-inset) 0;
  }
</style>
