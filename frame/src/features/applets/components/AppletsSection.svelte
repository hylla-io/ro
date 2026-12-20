<script lang="ts">
  import { IS_MAC } from "$shared/platform";
  import * as stage from "../lib/stage.svelte";
  // The section loads once there is an applet to show: most windows have none.
  const loadRow = () => import("./AppletsRow.svelte");
</script>

{#if IS_MAC && stage.list().length > 0}
  {#await loadRow() then { default: AppletsRow }}<AppletsRow />{/await}
{/if}
