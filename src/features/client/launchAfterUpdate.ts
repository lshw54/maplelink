import type { ClientDownloadReportDto, ClientScanReportDto } from "../../lib/types";

export async function launchAfterUpdate(
  result: ClientDownloadReportDto,
  verify: () => Promise<ClientScanReportDto | null>,
  launch: () => Promise<number>,
) {
  if (
    result.cancelled ||
    result.requested === 0 ||
    result.written !== result.requested ||
    result.failures.length
  )
    return;
  // A successful batch may only cover a subset of the original issues.
  const scan = await verify();
  if (
    !scan ||
    scan.cancelled ||
    scan.issueCount !== 0 ||
    scan.totalFiles === 0 ||
    scan.okFiles !== scan.totalFiles
  )
    return;
  await launch();
}
