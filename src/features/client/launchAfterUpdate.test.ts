import { expect, it } from "vitest";
import { shouldLaunchAfterUpdate } from "./launchAfterUpdate";

const result = { requested: 1, written: 1, failures: [], cancelled: false };
const scan = {
  okFiles: 1,
  totalFiles: 2,
  issueCount: 1,
  files: [
    { path: "a", kind: "missing" as const, expectedSize: 1, localSize: null },
    { path: "b", kind: null, expectedSize: 1, localSize: 1 },
  ],
  extraFiles: [],
  bytesToFetch: 1,
  cancelled: false,
};

it("uses the original scan and successful writes without a second scan", () => {
  expect(shouldLaunchAfterUpdate(scan, ["a"], result)).toBe(true);
  expect(shouldLaunchAfterUpdate({ ...scan, patchBytes: 0 }, ["a"], result)).toBe(true);
});

it("skips cancelled, empty, failed and incomplete transfers", () => {
  for (const change of [
    { cancelled: true },
    { requested: 0, written: 0 },
    { written: 0 },
    { failures: [{ path: "a", error: "failed" }] },
  ]) {
    expect(shouldLaunchAfterUpdate(scan, ["a"], { ...result, ...change })).toBe(false);
  }
});

it("rejects partial selections, mismatched paths and incomplete scans", () => {
  const partial = {
    ...scan,
    okFiles: 0,
    issueCount: 2,
    files: scan.files.map((f) => ({ ...f, kind: "missing" as const })),
  };
  expect(shouldLaunchAfterUpdate(partial, ["a"], result)).toBe(false);
  expect(shouldLaunchAfterUpdate(scan, ["b"], result)).toBe(false);
  expect(shouldLaunchAfterUpdate({ ...scan, cancelled: true }, ["a"], result)).toBe(false);
  expect(shouldLaunchAfterUpdate({ ...scan, totalFiles: 3 }, ["a"], result)).toBe(false);
});
