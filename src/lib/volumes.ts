import type { VolumeChange, VolumeInfo } from "./types";

/**
 * The volume a path is the mount point of, so a recorded root of "/" reads as
 * its volume's name rather than as a mount path.
 */
export function volumeName(
  volumes: readonly Pick<VolumeInfo, "mount" | "name">[] | undefined,
  path: string,
): string | undefined {
  const name = volumes?.find((volume) => volume.mount === path)?.name;
  return name || undefined;
}

/** Volume labels for a change notice, preferring the label over the mount. */
export function volumeChangeLabels(
  changes: readonly Pick<VolumeChange, "name" | "mount">[],
): string {
  return changes.map((change) => change.name || change.mount).join(", ");
}

export interface VolumeUsage {
  totalBytes: number;
  usedBytes: number;
  freeBytes: number;
  usedFraction: number;
}

/** Used and free space of one volume, with bad figures clamped to its total. */
export function volumeUsage(
  volume: Pick<VolumeInfo, "total_bytes" | "used_bytes">,
): VolumeUsage {
  const totalBytes = Math.max(0, volume.total_bytes);
  const usedBytes = Math.min(Math.max(0, volume.used_bytes), totalBytes);
  return {
    totalBytes,
    usedBytes,
    freeBytes: totalBytes - usedBytes,
    usedFraction: totalBytes ? usedBytes / totalBytes : 0,
  };
}

export type VolumeTotals = VolumeUsage;

export type UsageLevel = "ok" | "low" | "critical";

/** A volume's remaining space, for colouring its usage bar. */
export function usageLevel(
  usage: Pick<VolumeUsage, "freeBytes" | "totalBytes">,
): UsageLevel {
  if (usage.totalBytes <= 0) return "ok";
  const free = usage.freeBytes / usage.totalBytes;
  if (free < 0.1) return "critical";
  if (free < 0.2) return "low";
  return "ok";
}

/** Used and free space across every attached volume. */
export function volumeTotals(volumes: readonly VolumeInfo[]): VolumeTotals {
  let totalBytes = 0;
  let usedBytes = 0;
  for (const volume of volumes) {
    const usage = volumeUsage(volume);
    totalBytes += usage.totalBytes;
    usedBytes += usage.usedBytes;
  }
  return {
    totalBytes,
    usedBytes,
    freeBytes: totalBytes - usedBytes,
    usedFraction: totalBytes ? usedBytes / totalBytes : 0,
  };
}

export interface VolumeGroup {
  id: string;
  /** The disk's media or model name; empty when the platform has none. */
  name: string;
  index: number | null;
  network: boolean;
  volumes: VolumeInfo[];
}

const NETWORK_GROUP = "network";

/**
 * Group volumes by the physical disk they live on. Volumes whose platform
 * cannot name a disk stay on their own, except for network shares, which share
 * one group because no disk backs them.
 */
export function groupVolumes(volumes: readonly VolumeInfo[]): VolumeGroup[] {
  const groups = new Map<string, VolumeGroup>();
  for (const volume of volumes) {
    const id =
      volume.disk_id ||
      (volume.network ? NETWORK_GROUP : `volume:${volume.id}`);
    const existing = groups.get(id);
    if (existing) {
      existing.volumes.push(volume);
      continue;
    }
    groups.set(id, {
      id,
      name: volume.disk_name ?? "",
      index: volume.disk_index ?? null,
      network: !volume.disk_id && volume.network,
      volumes: [volume],
    });
  }

  const result = [...groups.values()];
  for (const group of result) {
    group.volumes.sort(compareVolumes);
    for (const volume of group.volumes) {
      if (!group.name && volume.disk_name) group.name = volume.disk_name;
      if (group.index == null && volume.disk_index != null)
        group.index = volume.disk_index;
    }
  }
  return result.sort(compareGroups);
}

function compareVolumes(a: VolumeInfo, b: VolumeInfo): number {
  if (a.is_home !== b.is_home) return a.is_home ? -1 : 1;
  return a.mount < b.mount ? -1 : a.mount > b.mount ? 1 : 0;
}

function compareGroups(a: VolumeGroup, b: VolumeGroup): number {
  const rank = (group: VolumeGroup) =>
    group.network
      ? 3
      : group.volumes.some((volume) => volume.is_home)
        ? 0
        : group.volumes.some((volume) => volume.removable)
          ? 2
          : 1;
  if (rank(a) !== rank(b)) return rank(a) - rank(b);
  const nameA = a.name.toLowerCase();
  const nameB = b.name.toLowerCase();
  if (nameA !== nameB) return nameA < nameB ? -1 : 1;
  return a.id < b.id ? -1 : a.id > b.id ? 1 : 0;
}
