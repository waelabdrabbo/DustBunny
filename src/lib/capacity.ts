/** The parts of a volume the capacity bar needs. */
export interface CapacityVolume {
  id: string;
  total_bytes: number;
  used_bytes: number;
}

export interface CapacitySlice {
  volume: CapacityVolume;
  percent: number;
}

export interface Capacity {
  slices: CapacitySlice[];
  usedPercent: number;
  freePercent: number;
  totalBytes: number;
  usedBytes: number;
}

/**
 * Split the attached volumes into a 100-part bar: each volume's used share of
 * the combined capacity, with the remainder free. Volumes that report no used
 * space are left out of the bar; a volume that over-reports is clamped to its
 * own total so one bad figure cannot overflow the track.
 */
export function capacity(volumes: readonly CapacityVolume[]): Capacity {
  let totalBytes = 0;
  let usedBytes = 0;
  const shares: { volume: CapacityVolume; bytes: number }[] = [];

  for (const volume of volumes) {
    const total = Math.max(0, volume.total_bytes);
    const used = Math.min(Math.max(0, volume.used_bytes), total);
    totalBytes += total;
    usedBytes += used;
    if (used > 0) shares.push({ volume, bytes: used });
  }

  if (!totalBytes) {
    return { slices: [], usedPercent: 0, freePercent: 0, totalBytes: 0, usedBytes: 0 };
  }

  const usedPercent = (usedBytes / totalBytes) * 100;
  return {
    slices: shares.map((share) => ({
      volume: share.volume,
      percent: (share.bytes / totalBytes) * 100,
    })),
    usedPercent,
    freePercent: Math.max(0, 100 - usedPercent),
    totalBytes,
    usedBytes,
  };
}
