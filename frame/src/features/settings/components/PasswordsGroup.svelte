<script lang="ts">
  import { preferences } from "$domain/preferences";
  import * as m from "$shared/i18n/messages";
  import SettingsGroup from "$shared/ui/SettingsGroup";
  import SettingsRow from "$shared/ui/SettingsRow";
  import Switch from "$shared/ui/Switch";

  // On unless saved as "false".
  const NEXT_FIELD = "passwords.next-field";
</script>

<SettingsGroup title={m.passwords_group()} description={m.passwords_group_help()}>
  <SettingsRow
    settingId={NEXT_FIELD}
    title={m.passwords_next_field()}
    description={m.passwords_next_field_help()}
  >
    <Switch
      label={m.passwords_next_field()}
      labelHidden
      checked={preferences.value(NEXT_FIELD) !== "false"}
      disabled={preferences.saving()}
      onchange={(on) => void preferences.set(NEXT_FIELD, String(on))}
    />
  </SettingsRow>
</SettingsGroup>
