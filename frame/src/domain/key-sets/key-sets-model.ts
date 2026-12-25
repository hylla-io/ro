import * as m from "$shared/i18n/messages";
import type {
  KeySetFault,
  KeySetProviderInput,
  KeySetProviderView,
  KeySetStanding,
  KeySetView,
  RemovedKeySet,
  ShownName,
  WorkModelProvider,
} from "$shared/ipc/bindings";
import { deviceName, setName } from "$shared/lib/shown-name";

/** Where a set's keys are, in one sentence: "Keys are on my-studio only." */
export function standingText(standing: KeySetStanding): string {
  switch (standing.kind) {
    case "here":
      return m.key_sets_here();
    case "nobody":
      return m.key_sets_nobody();
    case "on":
      if (standing.names.length === 0) return m.key_sets_nobody();
      return standing.names.length === 1
        ? m.key_sets_only_on({ name: computer(standing.names[0]!) })
        : m.key_sets_on({ names: list().format(standing.names.map(computer)) });
  }
}

const computer = (name: ShownName) => deviceName(name, m.sync_other_unnamed());

const list = () => new Intl.ListFormat(undefined, { type: "conjunction" });

/** A key typed for another server than the set names now, in a sentence;
 *  null while the key holds. "The server for Work changed to
 *  https://llm.example.com/v1." */
export function serverChangedText(
  set: Pick<KeySetView, "name">,
  provider: Pick<KeySetProviderView, "server_changed" | "endpoint">,
): string | null {
  if (!provider.server_changed) return null;
  const name = setName(set.name);
  return provider.endpoint
    ? m.key_sets_server_changed({ name, host: provider.endpoint })
    : m.key_sets_server_changed_own({ name });
}

/** A server the set names that this computer has not been allowed to use, in
 *  a sentence with its whole address and the models, with the name of the
 *  button that allows exactly those; null when there is nothing to allow. */
export function needsYesText(
  set: Pick<KeySetView, "name">,
  provider: Pick<KeySetProviderView, "needs_yes" | "endpoint" | "models">,
): { line: string; label: string; server: string } | null {
  const server = provider.endpoint;
  if (!provider.needs_yes || !server) return null;
  const name = setName(set.name);
  return {
    line: provider.models.length
      ? m.key_sets_needs_yes_models({ name, server, models: list().format(provider.models) })
      : m.key_sets_needs_yes({ name, server }),
    label: m.key_sets_use_server_label({ name, server }),
    server,
  };
}

/** The models another computer gave a set after a key was typed for it here,
 *  in a question, with the name of the button that allows exactly those; null
 *  when nothing changed. "my-air changed the models of Work to llama. Use
 *  them?" */
export function modelsChangedText(
  set: Pick<KeySetView, "name" | "changed_by">,
  provider: Pick<KeySetProviderView, "models_changed" | "models">,
): { line: string; label: string } | null {
  if (!provider.models_changed) return null;
  const name = setName(set.name);
  const by = set.changed_by && computer(set.changed_by);
  if (provider.models.length === 0)
    return {
      line: by
        ? m.key_sets_models_changed_usual({ by, name })
        : m.key_sets_models_changed_usual_unnamed({ name }),
      label: m.key_sets_use_models_label_usual({ name }),
    };
  const models = list().format(provider.models);
  return {
    line: by
      ? m.key_sets_models_changed({ by, name, models })
      : m.key_sets_models_changed_unnamed({ name, models }),
    label: m.key_sets_use_models_label({ name, models }),
  };
}

/** The name of the field a key is typed in: with the address it goes to, where
 *  the set names one. */
export function keyFieldText(name: string, provider: string, server: string | null): string {
  return server
    ? m.key_sets_key_field_server({ server, name })
    : m.key_sets_key_field({ provider, name });
}

/** What a row showed when its person began to type a key or read a question. */
export type Seen = {
  set: string;
  provider: WorkModelProvider;
  server: string | null;
  models: string[];
};

export const seen = (set: KeySetView, provider: KeySetProviderView): Seen => ({
  set: set.id,
  provider: provider.provider,
  server: provider.endpoint,
  models: [...provider.models],
});

/** The provider's row in `sets`, while it still shows what `saw` holds. */
export function stillThere(
  sets: readonly KeySetView[],
  saw: Seen,
): { set: KeySetView; provider: KeySetProviderView } | null {
  const set = sets.find((each) => each.id === saw.set);
  const provider = set?.providers.find((each) => each.provider === saw.provider);
  if (!set || !provider || provider.endpoint !== saw.server) return null;
  const same =
    provider.models.length === saw.models.length &&
    provider.models.every((model, at) => model === saw.models[at]);
  return same ? { set, provider } : null;
}

/** Where a set this computer only uses is changed; null for one it may
 *  change. "Made on my-air. Change it there." */
export function madeOnText(set: Pick<KeySetView, "made_on" | "editable">): string | null {
  if (set.editable) return null;
  const name = deviceName(set.made_on, "");
  return name ? m.key_sets_made_on({ name }) : m.key_sets_made_elsewhere();
}

/** The set's own server, where it has one, in a sentence. */
export function onlyText(set: Pick<KeySetView, "only_on" | "only_here">): string | null {
  if (set.only_here) return m.key_sets_local_here();
  return set.only_on ? m.key_sets_local_on({ name: computer(set.only_on) }) : null;
}

/** The rooms a set is used by, by name: rooms this computer does not show
 *  are counted. "Work, Study and 1 more room". */
export function roomsText(rooms: readonly string[], names: ReadonlyMap<string, string>): string {
  const known = rooms.flatMap((id) => {
    const name = names.get(id);
    return name ? [name] : [];
  });
  const more = rooms.length - known.length;
  const parts = more > 0 ? [...known, m.key_sets_more_rooms({ count: String(more) })] : known;
  return list().format(parts);
}

/** A set's providers as the frame sends them back. */
export function inputs(set: KeySetView): KeySetProviderInput[] {
  return set.providers.map((each) => ({
    provider: each.provider,
    endpoint: each.endpoint,
    models: [...each.models],
  }));
}

/** The set's providers with `provider` added at the end. */
export function withProvider(set: KeySetView, provider: WorkModelProvider): KeySetProviderInput[] {
  const kept = inputs(set);
  if (kept.some((each) => each.provider === provider)) return kept;
  return [...kept, { provider, endpoint: null, models: [] }];
}

/** The set's providers without `provider`. */
export function withoutProvider(
  set: KeySetView,
  provider: WorkModelProvider,
): KeySetProviderInput[] {
  return inputs(set).filter((each) => each.provider !== provider);
}

/** The set's providers with one provider's address and model changed; an
 *  empty field clears it. */
export function withChange(
  set: KeySetView,
  provider: WorkModelProvider,
  endpoint: string,
  model: string,
): KeySetProviderInput[] {
  return inputs(set).map((each) =>
    each.provider === provider
      ? {
          provider,
          endpoint: endpoint.trim() || null,
          models: model.trim() ? [model.trim(), ...each.models.slice(1)] : each.models.slice(1),
        }
      : each,
  );
}

/** Why the last change was not kept, in words. */
export function faultText(fault: KeySetFault): string {
  switch (fault) {
    case "taken":
      return m.key_sets_taken();
    case "bad_name":
      return m.key_sets_bad_name();
    case "bad_providers":
      return m.key_sets_bad_providers();
    case "not_here":
      return m.key_sets_not_here();
    case "not_yours":
      return m.key_sets_not_yours();
    case "moved":
      return m.key_sets_moved();
    case "full":
      return m.key_sets_full();
    case "vault":
      return m.ai_key_keychain();
    case "failed":
      return m.key_sets_failed();
  }
}

/** A set that ended whose keys are still here (another computer removed it,
 *  the computer that made it left the group, or it is from an older ro), in
 *  words: its title, the line under it, and the name of its Delete button. */
export function removedWords(set: RemovedKeySet): { title: string; line: string; label: string } {
  const title = setName(set.name);
  const by = deviceName(set.by, "");
  const label = set.name
    ? m.key_sets_delete_keys_label({ name: title })
    : m.key_sets_delete_keys_label_unnamed();
  return { title, line: endedLine(set, title, by), label };
}

function endedLine(set: RemovedKeySet, name: string, by: string): string {
  switch (set.how) {
    case "old":
      return m.key_sets_ended_old();
    case "with_maker":
      return set.name ? m.key_sets_ended({ name }) : m.key_sets_ended_unnamed();
    case "removed":
      if (set.name)
        return by ? m.key_sets_removed_on({ name, by }) : m.key_sets_removed_elsewhere({ name });
      return by ? m.key_sets_removed_unnamed_on({ by }) : m.key_sets_removed_unnamed_elsewhere();
  }
}
