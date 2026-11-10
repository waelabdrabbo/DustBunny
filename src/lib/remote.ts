import type {
  CloudRemote,
  RootCoverage,
  RootSource,
  ScanOrigin,
} from "./types";

interface RemoteLike {
  origin?: ScanOrigin | null;
  roots?: RootCoverage[];
}

export function isRemoteOrigin(origin: ScanOrigin | null | undefined): boolean {
  return Boolean(origin && origin.kind !== "local");
}

export function isRemoteSummary(
  summary: RemoteLike | null | undefined,
): boolean {
  if (!summary) return false;
  return (
    isRemoteOrigin(summary.origin) ||
    (summary.roots ?? []).some((root) => isRemoteRoot(root))
  );
}

export function isRemoteRoot(root: RootCoverage): boolean {
  return Boolean(root.read_only || (root.source && root.source !== "local"));
}

/** A root on a filesystem mounted read-only, such as a mounted image. */
export function isReadOnlyVolumeRoot(root: RootCoverage): boolean {
  return Boolean(root.read_only_mount);
}

/** A run whose every root sits on a filesystem mounted read-only. */
export function isReadOnlyVolumeSummary(
  summary: RemoteLike | null | undefined,
): boolean {
  const roots = summary?.roots ?? [];
  return roots.length > 0 && roots.every(isReadOnlyVolumeRoot);
}

export function sourceOf(root: RootCoverage): RootSource {
  return root.source ?? (root.read_only ? "cloud" : "local");
}

export function providerLabel(provider: string | null | undefined): string {
  switch (provider) {
    case "drive":
    case "google_drive":
      return "Google Drive";
    case "onedrive":
      return "OneDrive";
    case "dropbox":
      return "Dropbox";
    case "box":
      return "Box";
    case "s3":
      return "Amazon S3";
    case "webdav":
      return "WebDAV";
    case "sftp":
      return "SFTP";
    case "pcloud":
      return "pCloud";
    case "iclouddrive":
      return "iCloud Drive";
    default:
      return provider || "rclone remote";
  }
}

export function originLabel(origin: ScanOrigin | null | undefined): string {
  if (!origin || origin.kind === "local") return "This computer";
  if (origin.kind === "ssh") {
    const host =
      origin.host.includes(":") && !origin.host.startsWith("[")
        ? `[${origin.host}]`
        : origin.host;
    const where =
      origin.port && origin.port !== 22 ? `${host}:${origin.port}` : host;
    return `${origin.user}@${where}`;
  }
  return providerLabel(origin.provider) || origin.remote;
}

export function rootLabel(root: RootCoverage): string {
  const source = sourceOf(root);
  if (source === "local") return root.display_path;
  if (source === "ssh") {
    const match = /^ssh:\/\/([^@]+)@([^/:]+)(?::(\d+))?(.*)$/.exec(
      root.display_path,
    );
    if (match) {
      const [, user, host, port, path] = match;
      const where = port ? `${host}:${port}` : host;
      return `${user}@${where}${path || "/"}`;
    }
    return root.display_path;
  }
  return root.display_path;
}

export function sourceLabel(root: RootCoverage): string {
  switch (sourceOf(root)) {
    case "ssh":
      return "SSH";
    case "cloud":
      return "Cloud";
    default:
      return "Local";
  }
}

export function cloudRemotesWithLabels(
  remotes: CloudRemote[],
): Array<CloudRemote & { label: string }> {
  return remotes.map((remote) => ({
    ...remote,
    label: providerLabel(remote.provider),
  }));
}

export function joinCloudPath(remote: string, path: string): string {
  const trimmed = path.trim().replace(/^\/+|\/+$/g, "");
  return trimmed ? `${remote}:${trimmed}` : `${remote}:`;
}

export function defaultSshPort(value: string): number {
  const port = Number(value);
  return Number.isInteger(port) && port > 0 && port < 65536 ? port : 22;
}
