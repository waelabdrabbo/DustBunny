import {
  ClockIcon,
  CodeIcon,
  CopyIcon,
  CpuIcon,
  DownloadSimpleIcon,
  GhostIcon,
  HardDriveIcon,
  RobotIcon,
  ScrollIcon,
  SparkleIcon,
  TrashIcon,
} from "@phosphor-icons/react";
import type { Icon as PhosphorIcon } from "@phosphor-icons/react";
import type { CleanupCategory } from "@/lib/types";

export const categoryIcon: Record<CleanupCategory, PhosphorIcon> = {
  developer_artifacts: CodeIcon,
  caches: HardDriveIcon,
  logs: ScrollIcon,
  temp: SparkleIcon,
  ai_tools: RobotIcon,
  app_leftovers: GhostIcon,
  system_data: CpuIcon,
  old_downloads: DownloadSimpleIcon,
  old_files: ClockIcon,
  duplicates: CopyIcon,
  large_files: HardDriveIcon,
  trash: TrashIcon,
};
