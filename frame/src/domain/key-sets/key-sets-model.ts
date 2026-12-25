import * as m from "$shared/i18n/messages";
import type {
  KeySetFault,
  KeySetProviderInput,
  KeySetProviderView,
  KeySetStanding,
  KeySetView,
  RemovedKeySet,
  WorkModelProvider,
} from "$shared/ipc/bindings";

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
        ? m.key_sets_only_on({ name: standing.names[0]! })
        : m.key_sets_on({ names: list().format(standing.names) });
  }
}

const list = () => new Intl.ListFormat(undefined, { type: "conjunction" });

/** A key typed for another server than the set names now, in a sentence;
 *  null while the key holds. "The server for Work changed to my-studio." */
export function serverChangedText(
  set: Pick<KeySetView, "name">,
  provider: Pick<KeySetProviderView, "server_changed" | "server_now">,
): string | null {
  if (!provider.server_changed) return null;
  return provider.server_now
    ? m.key_sets_server_changed({ name: set.name, host: provider.server_now })
    : m.key_sets_server_changed_own({ name: set.name });
}

/** The set's own server, where it has one, in a sentence. */
export function onlyText(set: Pick<KeySetView, "only_on" | "only_here">): string | null {
  if (set.only_here) return m.key_sets_local_here();
  return set.only_on ? m.key_sets_local_on({ name: set.only_on }) : null;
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
    case "full":
      return m.key_sets_full();
    case "vault":
      return m.ai_key_keychain();
    case "failed":
      return m.key_sets_failed();
  }
}

/** A set another computer removed whose keys are still here, in words: its
 *  title, the line under it, and the name of its Delete button. */
export function removedWords(set: RemovedKeySet): { title: string; line: string; label: string } {
  const { name, by } = set;
  if (name === null)
    return {
      title: m.key_sets_removed_unnamed(),
      line: by ? m.key_sets_removed_unnamed_on({ by }) : m.key_sets_removed_unnamed_elsewhere(),
      label: m.key_sets_delete_keys_label_unnamed(),
    };
  return {
    title: name,
    line: by ? m.key_sets_removed_on({ name, by }) : m.key_sets_removed_elsewhere({ name }),
    label: m.key_sets_delete_keys_label({ name }),
  };
}
