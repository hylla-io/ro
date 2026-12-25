import { copy } from "../copy";
import type { HouseholdDevice } from "../ipc";

type Named = Pick<HouseholdDevice, "name" | "callsItself">;

/** A device's name inside a sentence. While any device of the lists gave
 *  itself this name, it is said as a claim. */
export function spokenName(name: string, ...lists: (readonly Named[] | undefined)[]): string {
  return lists
    .flatMap((devices) => devices ?? [])
    .some((device) => device.callsItself && device.name === name)
    ? copy.claimedDevice(name)
    : name;
}
