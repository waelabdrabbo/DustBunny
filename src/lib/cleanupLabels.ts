import type { CleanupCategory } from "./types";

/** Translation key for what a cleanup category covers. */
export const cleanupDefinitionKey: Record<CleanupCategory, string> = {
  developer_artifacts: "defDeveloper",
  caches: "defCaches",
  temp: "defTemp",
  logs: "defLogs",
  ai_tools: "defAiTools",
  app_leftovers: "defAppLeftovers",
  system_data: "defSystemData",
  old_downloads: "defDownloads",
  old_files: "defOldFiles",
  duplicates: "defDuplicates",
  large_files: "defLargeFiles",
  trash: "defTrash",
};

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
