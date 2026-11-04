import type { VolumeInfo } from "./types";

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
