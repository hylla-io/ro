<script lang="ts">
  import Select from "$shared/ui/Select";
  import * as m from "$shared/i18n/messages";
  import type { RemoteAsk } from "../../lib/remote-ask.svelte";

  /** Which computer runs the next request. It changes no room's settings. */
  let { remote }: { remote: RemoteAsk } = $props();
</script>

{#if remote.first}
  <div class="runs-on">
    <Select
      label={m.agent_work_runs_on()}
      labelHidden
      value={remote.place}
      options={[
        { value: "here", label: m.agent_run_here() },
        { value: "first", label: remote.name },
      ]}
      onchange={(place) => remote.pick(place === "first" ? "first" : "here")}
    />
  </div>
{/if}

<style>
  .runs-on {
    max-inline-size: 180px;
  }
</style>
