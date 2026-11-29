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
  installers: "defInstallers",
  old_downloads: "defDownloads",
  old_files: "defOldFiles",
  duplicates: "defDuplicates",
  structural: "defStructural",
  cloud_local_copies: "defCloudLocalCopies",
  large_files: "defLargeFiles",
  trash: "defTrash",
  manual: "defManual",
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
  installers: "catInstallers",
  old_downloads: "catOldDownloads",
  old_files: "catOldFiles",
  duplicates: "catDuplicates",
  structural: "catStructural",
  cloud_local_copies: "catCloudLocalCopies",
  large_files: "catLargeFiles",
  trash: "catTrash",
  manual: "catManual",
};
