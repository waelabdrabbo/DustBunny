import {
  Bot,
  Clock,
  Code,
  Copy,
  Cpu,
  Download,
  HardDrive,
  PackageX,
  ScrollText,
  Sparkles,
  Trash2,
  type LucideIcon,
} from "lucide-react";
import type { CleanupCategory } from "@/lib/types";

export const categoryIcon: Record<CleanupCategory, LucideIcon> = {
  developer_artifacts: Code,
  caches: HardDrive,
  logs: ScrollText,
  temp: Sparkles,
  ai_tools: Bot,
  app_leftovers: PackageX,
  system_data: Cpu,
  old_downloads: Download,
  old_files: Clock,
  duplicates: Copy,
  large_files: HardDrive,
  trash: Trash2,
};
