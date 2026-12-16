import type { ClientDownloadReportDto, ClientScanReportDto } from "../../lib/types";

// The backend verifies each downloaded or rebuilt file before counting it as written.
export function shouldLaunchAfterUpdate(
  scan: ClientScanReportDto,
  paths: readonly string[],
  result: ClientDownloadReportDto,
): boolean {
  if (
    scan.cancelled ||
    scan.issueCount === 0 ||
    scan.files.length !== scan.totalFiles ||
    result.cancelled ||
    result.failures.length > 0 ||
    result.requested !== scan.issueCount ||
    result.written !== result.requested
  )
    return false;

  const selected = new Set(paths);
  return (
    selected.size === scan.issueCount &&
    scan.files.every((file) => file.kind === null || selected.has(file.path))
  );
}
