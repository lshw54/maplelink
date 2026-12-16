import { expect, it, vi } from "vitest";
import { loadManifest } from "./loadManifest";

const fresh = { cachedAt: null };
const cached = { cachedAt: "2026-12-01" };
it("leaves VPN off when a fresh manifest is available", async () => {
  const fetch = vi.fn().mockResolvedValue(fresh);
  const enable = vi.fn();
  expect(await loadManifest(false, fetch, enable)).toBe(fresh);
  expect(fetch.mock.calls).toEqual([[false]]);
  expect(enable).not.toHaveBeenCalled();
});
it("switches on before retrying a failed request", async () => {
  const enable = vi.fn();
  const fetch = vi
    .fn()
    .mockRejectedValueOnce(Error("offline"))
    .mockImplementationOnce(async () => {
      expect(enable).toHaveBeenCalledOnce();
      return fresh;
    });
  expect(await loadManifest(false, fetch, enable)).toBe(fresh);
  expect(fetch.mock.calls).toEqual([[false], [true]]);
});
it("tries VPN before accepting stale data and retains it if the worker fails", async () => {
  const fetch = vi.fn().mockResolvedValueOnce(cached).mockRejectedValueOnce(Error("worker"));
  expect(await loadManifest(false, fetch, vi.fn())).toBe(cached);
  expect(fetch.mock.calls).toEqual([[false], [true]]);
});
it("does not retry an already accelerated request", async () => {
  const fetch = vi.fn().mockRejectedValue(Error("offline"));
  await expect(loadManifest(true, fetch, vi.fn())).rejects.toThrow("offline");
  expect(fetch.mock.calls).toEqual([[true]]);
});
