import { expect, test } from "vitest";
import {
  askAboutUpdateChecks,
  hasStoreExtensions,
  updateChecksAllowed,
  updateChecksAnswer,
} from "../update-checks";

const store = { sideloaded: false };
const file = { sideloaded: true };

test.each([
  ["never asked, a store extension", "", [store], true],
  ["never asked, a store and a file extension", "", [file, store], true],
  ["never asked, file extensions only", "", [file], false],
  ["never asked, nothing installed", "", [], false],
  ["allowed", "allowed", [store], false],
  ["refused", "refused", [store], false],
  ["an unknown stored value", "maybe", [store], true],
] as const)("asks about update checks when %s: %s", (_, setting, installed, expected) => {
  expect(askAboutUpdateChecks(setting, installed)).toBe(expected);
});

test.each([
  ["", false],
  ["refused", false],
  ["true", false],
  ["allowed", true],
])("automatic checks with %j stored run: %s", (setting, expected) => {
  expect(updateChecksAllowed(setting)).toBe(expected);
});

test("an answer is kept as allowed or refused", () => {
  expect(updateChecksAnswer(true)).toBe("allowed");
  expect(updateChecksAnswer(false)).toBe("refused");
  expect(hasStoreExtensions([file])).toBe(false);
  expect(hasStoreExtensions([file, store])).toBe(true);
});
