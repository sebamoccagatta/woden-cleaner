/**
 * A storage drive as the dashboard displays it. Filled by the system
 * information service (feat/system-overview); until then the list is empty.
 */
export interface DriveInfo {
  /** Opaque, stable identifier from the backend. */
  id: string;
  /** Volume label, e.g. "Windows". */
  label: string;
  /** Mount point for display, e.g. "C:". */
  mountPoint: string;
  totalBytes: number;
  usedBytes: number;
}
