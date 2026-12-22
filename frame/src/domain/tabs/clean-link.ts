import { commands, type LinkClean } from "$shared/ipc/bindings";

/**
 * The address to copy for `url`. Native takes tracking codes out unless the
 * person turned that off; chrome holds no copy of the rule. When native
 * cannot answer, the address is copied as it is, as before this setting.
 */
export async function cleanLink(url: string): Promise<LinkClean> {
  try {
    return await commands.linkClean(url);
  } catch {
    return { clean: url, changed: false };
  }
}
