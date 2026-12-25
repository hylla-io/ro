import {
  commands,
  type AgentFallback,
  type AgentWorkStatus,
  type RoomAgentWork,
} from "$shared/ipc/bindings";

/*
 * Agent work by room: which computer runs each room's agent work, the
 * person's usual order, and which computers may start agent work here. Rust
 * keeps it as household records (desktop/src/sync_agent_work.rs). Each call
 * answers what native holds after it; null when native did not answer.
 */

export async function status(): Promise<AgentWorkStatus | null> {
  try {
    return await commands.agentWorkStatus();
  } catch {
    return null;
  }
}

export async function setUsual(order: string[]): Promise<AgentWorkStatus | null> {
  try {
    return await commands.agentWorkSetUsual(order);
  } catch {
    return null;
  }
}

export async function setAllowed(
  device: string,
  allowed: boolean,
): Promise<AgentWorkStatus | null> {
  try {
    return await commands.agentWorkSetAllowed(device, allowed);
  } catch {
    return null;
  }
}

export async function setSends(device: string, sends: boolean): Promise<AgentWorkStatus | null> {
  try {
    return await commands.agentWorkSetSends(device, sends);
  } catch {
    return null;
  }
}

export async function room(space: string): Promise<RoomAgentWork | null> {
  try {
    return await commands.roomAgentWork(space);
  } catch {
    return null;
  }
}

export async function setRoomKeys(
  space: string,
  set: string | null,
): Promise<RoomAgentWork | null> {
  try {
    return await commands.roomKeySetSet(space, set);
  } catch {
    return null;
  }
}

export async function setRoom(
  space: string,
  runner: string,
  fallback: AgentFallback,
): Promise<RoomAgentWork | null> {
  try {
    return await commands.roomAgentWorkSet(space, runner, fallback);
  } catch {
    return null;
  }
}
