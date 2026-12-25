import { copy } from "../copy";
import type { HouseholdDevice } from "../ipc";

/** A device's name inside a sentence. While any device of the group gave
 *  itself this name, it is said as a claim. */
export function spokenName(name: string, devices: readonly HouseholdDevice[] = []): string {
  return devices.some((device) => device.callsItself && device.name === name)
    ? copy.claimedDevice(name)
    : name;
}
