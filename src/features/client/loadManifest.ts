// The backend tries each configured source before returning a cached list
// or a failure. Switch process once, keeping any usable offline copy.
export async function loadManifest<T extends { cachedAt: string | null }>(
  vpn: boolean,
  fetchList: (vpn: boolean) => Promise<T>,
  enableVpn: () => void,
): Promise<T> {
  if (vpn) return fetchList(true);
  const cached = await fetchList(false).catch(() => null);
  if (cached && !cached.cachedAt) return cached;
  enableVpn();
  try {
    return await fetchList(true);
  } catch (error) {
    if (cached) return cached;
    throw error;
  }
}
