/** TypeScript DTOs and domain models shared across frontend hooks and components. */
export type Toast = {
  id: number;
  message: string;
  type: 'info' | 'error' | 'success';
};

export type AppConfig = { library_root?: string | null };

export type ItemDto = {
  item_id: number;
  source: string;
  source_id: string;
  remote_url?: string | null;
  file_abs: string;
  file_rel: string;
  thumb_abs?: string | null;
  media_url?: string | null;
  ext?: string | null;
  sources: string[];
  rating?: string | null;
  fav_count?: number | null;
  score_total?: number | null;
  timestamp?: string | null;
  added_at: string;
  tags_general: string[];
  tags_artist: string[];
  tags_copyright: string[];
  tags_character: string[];
  tags_species: string[];
  tags_meta: string[];
  tags_lore: string[];
};

export type LibraryItem = {
  item_id: number;
  source: string;
  source_id: string;
  remote_url?: string | null;
  url: string;
  thumbUrl?: string;
  ext?: string | null;
  tags: string[];
  artist: string[];
  sources: string[];
  rating?: string | null;
  fav_count?: number | null;
  score: { total: number };
  timestamp?: string | null;
  file_rel: string;
  tags_general: string[];
  tags_artist: string[];
  tags_copyright: string[];
  tags_character: string[];
  tags_species: string[];
  tags_meta: string[];
  tags_lore: string[];
};

export type SyncStatus = {
  running: boolean; cancelled: boolean; max_new_downloads?: number | null;
  scanned_pages: number; scanned_posts: number; skipped_existing: number;
  new_attempted: number; downloaded_ok: number; failed_downloads: number;
  unavailable: number; last_error?: string | null; started_at?: string | null;
};

export type UnavailableDto = { source: string; source_id: string; seen_at: string; reason: string; sources: string[] };

export type Feed = { id: number; name: string; query: string };

export type FeedPagingState = { beforeId: number | null; page?: number; done: boolean };

export type E621CredInfo = { username?: string | null; has_api_key: boolean };

export type E621TagSubscription = {
  id: number;
  tag_id: number;
  tag_name: string;
  category: number;
  created_at: string;
};

export type E621FollowResult = {
  subscription: E621TagSubscription | null;
  already_followed: boolean;
  resolved_tag: string;
  message: string;
};

export type CollectionDto = {
  collection_id: number;
  name: string;
  slug: string;
  item_count: number;
  created_at: string;
};

export type SavedSearchDto = {
  search_id: number;
  name: string;
  query: string;
  created_at: string;
};

export type FaCredInfo = {
  has_creds: boolean;
  username?: string | null;
  target_username?: string | null;
};

export type FASyncStatus = {
  running: boolean; scanned: number;
  pages_scanned?: number; processed?: number; total_to_fetch?: number;
  skipped_url: number; skipped_md5: number;
  imported: number; upgraded: number; errors: number;
  needs_user_action?: boolean; username?: string | null;
  current_message: string;
  last_error?: string | null; started_at?: string | null;
  download_started_at?: string | null;
};

export type FACreds = { a: string; b: string };

export type TwitterCredInfo = {
  has_creds: boolean;
  username?: string | null;
};

export type TwitterSyncStatus = {
  running: boolean;
  scanned: number;
  imported: number;
  skipped: number;
  skipped_md5?: number;
  errors: number;
  needs_user_action?: boolean;
  username?: string | null;
  current_message: string;
  last_error?: string | null;
  started_at?: string | null;
};

export type PoolInfo = {
  pool_id: number;
  name: string;
  post_count: number;
  post_count_exact?: boolean;
  cover_url: string;
  cover_ext: string;
};

export type PoolPost = {
  item_id: number;
  source_id: string;
  file_abs: string;
  ext: string;
  position: number;
};

export type PoolPostsPage = {
  posts: PoolPost[];
  total: number;
};

export type E621Post = {
  id: number;
  file: { url: string | null; ext: string; md5: string; width: number; height: number };
  preview: { url: string | null; width: number; height: number };
  sample: { url: string | null; width: number; height: number };
  score: { total: number };
  fav_count: number;
  rating: string;
  created_at: string;
  sources: string[];
  pools?: number[];
  is_favorited: boolean;
  tags: {
    general: string[];
    species: string[];
    character: string[];
    artist: string[];
    copyright: string[];
    meta: string[];
    lore: string[];
  };
};


export type MaintenanceProgress = {
  running: boolean;
  current: number;
  total: number;
  message: string;
  started_at?: string | null;
};

export type QueuedMaintenanceJob = {
  id: number;
  kind: string;
  label: string;
};

export type MaintenanceQueueSnapshot = {
  active: QueuedMaintenanceJob | null;
  queued: QueuedMaintenanceJob[];
};

export type DeletedPostInfo = {
  post_id: number;
  item_id: number;
  reason: string;
  tag_applied: string;
};

export type ZipExportProgress = {
  current: number;
  total: number;
  filename: string;
};

export type PoolSyncProgress = {
  running: boolean;
  current: number;
  total: number;
  message: string;
};

export type NamedCount = {
  name: string;
  count: number;
};

export type UnusualTagStat = {
  name: string;
  tag_type: string;
  count: number;
};

export type MonthBucket = {
  label: string;
  count: number;
};

export type HighlightPost = {
  item_id: number;
  source_id: string;
  artist: string;
  value: number;
  ext: string;
};

export type LibraryDetailedStats = {
  total_items: number;
  total_images: number;
  total_gifs: number;
  total_videos: number;
  trashed_items: number;
  total_pools: number;
  unique_artists: number;
  unique_tags: number;
  avg_tags_per_item: number;
  avg_score: number;
  media_bytes: number;
  thumb_cache_bytes: number;
  remote_cache_bytes: number;
  rating_safe: number;
  rating_questionable: number;
  rating_explicit: number;
  by_format: NamedCount[];
  by_source: NamedCount[];
  added_by_month: MonthBucket[];
  created_by_year: MonthBucket[];
  top_artists: NamedCount[];
  top_species: NamedCount[];
  top_characters: NamedCount[];
  top_general_tags: NamedCount[];
  unusual_tags: UnusualTagStat[];
  one_off_tags: UnusualTagStat[];
  highest_scored: HighlightPost | null;
  most_favorited: HighlightPost | null;
  most_tagged: HighlightPost | null;
  cached?: boolean;
  computed_at?: string | null;
  disk_usage_pending?: boolean;
};

export type FfmpegStatus = {
  available: boolean;
  version: string | null;
  platform: string;
  av1_fast_decoder?: string | null;
  vaapi_available?: boolean;
};

export type UpdateAssetInfo = {
  name: string;
  download_url: string;
  size: number;
};

export type UpdateCheckResult = {
  current_version: string;
  latest_version: string;
  update_available: boolean;
  release_url: string;
  release_notes: string;
  published_at: string | null;
  recommended_asset: UpdateAssetInfo | null;
  checksums_url: string | null;
  all_assets: UpdateAssetInfo[];
};

export type UpdateDownloadProgress = {
  downloaded_bytes: number;
  total_bytes: number;
  filename: string;
};

export type UpdateDownloadResult = {
  saved_path: string;
  sha256: string;
  verified: boolean;
};

export type MissingFileInfo = {
  item_id: number;
  source_id: string;
  file_rel: string;
};

export type LibraryHealthReport = {
  db_integrity_ok: boolean;
  db_integrity_message: string;
  total_items: number;
  trashed_items: number;
  missing_files_count: number;
  missing_files_sample: MissingFileInfo[];
  orphaned_files_count: number;
  orphaned_bytes: number;
  missing_thumbs_count: number;
  duplicate_md5_groups: number;
  duplicate_extra_files: number;
  thumb_cache_bytes: number;
  remote_cache_bytes: number;
};

export type RelatedPostDto = {
  source_id: string;
  item_id: number | null;
  in_library: boolean;
  thumb_abs: string | null;
  file_abs: string | null;
  preview_url: string | null;
  ext: string | null;
  rating: string | null;
};

export type PostRelationsDto = {
  parent: RelatedPostDto | null;
  children: RelatedPostDto[];
};
