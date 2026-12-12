import { expect, it, vi } from "vitest";
import { launchAfterUpdate } from "./launchAfterUpdate";

const result = { requested: 1, written: 1, failures: [], cancelled: false };
const clean = {
  okFiles: 1,
  totalFiles: 1,
  issueCount: 0,
  files: [],
  extraFiles: [],
  bytesToFetch: 0,
  cancelled: false,
};

it("launches once after verifying the repaired installation", async () => {
  const launch = vi.fn().mockResolvedValue(123);
  await launchAfterUpdate(result, async () => clean, launch);
  expect(launch).toHaveBeenCalledOnce();
});

it("skips cancelled, empty, failed and incomplete transfers", async () => {
  const verify = vi.fn();
  const launch = vi.fn();
  for (const change of [
    { cancelled: true },
    { requested: 0, written: 0 },
    { written: 0 },
    { failures: [{ path: "a", error: "failed" }] },
  ]) {
    await launchAfterUpdate({ ...result, ...change }, verify, launch);
  }
  expect(verify).not.toHaveBeenCalled();
  expect(launch).not.toHaveBeenCalled();
});

it("does not launch after a partial repair or a failed or cancelled check", async () => {
  const launch = vi.fn();
  for (const scan of [
    null,
    { ...clean, cancelled: true },
    { ...clean, issueCount: 1 },
    { ...clean, okFiles: 0 },
  ]) {
    await launchAfterUpdate(result, async () => scan, launch);
  }
  expect(launch).not.toHaveBeenCalled();
});
