import type { CleanupCategory } from "./types";

/** Translation key for a cleanup category's display name. */
export const cleanupCategoryKey: Record<CleanupCategory, string> = {
  developer_artifacts: "catDeveloperArtifacts",
  caches: "catCaches",
  temp: "catTemp",
  logs: "catLogs",
  ai_tools: "catAiTools",
  app_leftovers: "catAppLeftovers",
  system_data: "catSystemData",
  old_downloads: "catOldDownloads",
  old_files: "catOldFiles",
  duplicates: "catDuplicates",
  large_files: "catLargeFiles",
  trash: "catTrash",
};
