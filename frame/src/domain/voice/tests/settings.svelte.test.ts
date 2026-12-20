import { beforeEach, expect, test, vi } from "vitest";
import type { VoiceStatusV1 } from "$shared/ipc/bindings";
import { VoiceSettings } from "../settings.svelte";

const native = vi.hoisted(() => ({
  status: vi.fn<() => Promise<VoiceStatusV1>>(),
  listenModels: vi.fn<(listener: () => void) => Promise<() => void>>(),
}));

vi.mock("$shared/ipc/bindings", async () => {
  const { mockBindings } = await import("$shared/testing/bindings");
  return mockBindings({
    voiceStatus: native.status,
  });
});

vi.mock("$shared/ipc/native-events", () => ({
  events: {
    workModelsChanged: {
      listen: native.listenModels,
    },
  },
}));

const status = (): VoiceStatusV1 => ({
  version: 1,
  engines: ["on_device"],
  chosen: null,
  effective: "on_device",
  language: null,
  languages: ["en-US"],
  on_device: "en_US",
  microphone: "granted",
});

beforeEach(() => {
  vi.resetAllMocks();
  native.status.mockResolvedValue(status());
});

test("a refused subscription marks settings unavailable without reading", async () => {
  native.listenModels.mockRejectedValueOnce(new Error("subscription refused"));

  const settings = new VoiceSettings();
  await settings.start();

  expect(native.status).not.toHaveBeenCalled();
  expect(settings.unavailable).toBe(true);
  settings.dispose();
});

test("ignores an event during setup when the subscription is then refused", async () => {
  let modelsChanged!: () => void;
  let refuse!: (error: Error) => void;
  native.listenModels.mockImplementationOnce((listener) => {
    modelsChanged = listener;
    return new Promise((_, reject) => {
      refuse = reject;
    });
  });

  const settings = new VoiceSettings();
  const starting = settings.start();
  await Promise.resolve();
  modelsChanged();
  refuse(new Error("subscription refused"));
  await starting;

  expect(native.status).not.toHaveBeenCalled();
  expect(settings.unavailable).toBe(true);
  settings.dispose();
});

test("restarting while a previous start is still subscribing releases the stale listener", async () => {
  const stopFirst = vi.fn();
  const stopSecond = vi.fn();
  let staleListener: (() => void) | undefined;
  let finishFirst!: (stop: () => void) => void;

  native.listenModels
    .mockImplementationOnce((listener) => {
      staleListener = listener;
      return new Promise((resolve) => {
        finishFirst = resolve;
      });
    })
    .mockResolvedValueOnce(stopSecond);

  const settings = new VoiceSettings();
  const first = settings.start();
  settings.dispose();
  const second = settings.start();
  await second;

  expect(native.status).toHaveBeenCalledOnce();

  finishFirst(stopFirst);
  await first;

  expect(stopFirst).toHaveBeenCalledOnce();
  expect(stopSecond).not.toHaveBeenCalled();
  expect(native.status).toHaveBeenCalledOnce();

  staleListener?.();
  await Promise.resolve();
  expect(native.status).toHaveBeenCalledOnce();

  settings.dispose();
  expect(stopSecond).toHaveBeenCalledOnce();
});
