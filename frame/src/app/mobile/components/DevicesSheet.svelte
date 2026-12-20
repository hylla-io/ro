<script lang="ts">
  import type { MobileController } from "../controller.svelte";
  import { copy } from "../copy";
  import DevicesList from "./DevicesList.svelte";
  import Sheet from "./Sheet.svelte";

  let { app, wide }: { app: MobileController; wide: boolean } = $props();
</script>

<!-- What is open on the other devices, every space of each: the one way in
     from the bars and the sidebar, as the Mac's one Devices button. -->
<Sheet title={copy.devices} {wide} onclose={() => app.close()}>
  <div class="devices"><DevicesList {app} /></div>
</Sheet>

<style>
  .devices {
    padding: 0 8px 16px;
  }
</style>
