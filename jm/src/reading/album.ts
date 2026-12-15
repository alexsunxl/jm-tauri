import type { Session } from "../auth/session";
import { chapterImagePaths } from "./chapterImages";
import { createReadingTarget, createReadingWork, toNavigationId } from "./navigation";
import type { ReadingTarget, ReadingWork } from "./navigation";
import { latestReadProgress } from "./progress";
import type { ReadProgress } from "./progress";

export type Album = {
  id: string | number;
  series_id?: string | number;
  name?: string;
  author?: unknown;
  tags?: string[];
  description?: string;
  is_favorite?: boolean;
  likes?: number | string;
  total_views?: number | string;
  total_photos?: number | string;
  comment_total?: number | string;
  images?: unknown[];
  series?: Array<{
    id: string | number;
    sort?: string | number;
    name?: string;
  }>;
};

type CachedAlbum = {
  aid: string;
  album?: Album;
  chapters?: Record<string, { chapter?: unknown }>;
};

export type ReadingAlbum = {
  album: Album;
  work: ReadingWork;
  pageCounts?: Map<string, number>;
};

export async function loadReadingAlbum(aid: string, cookies?: Session["cookies"]): Promise<ReadingAlbum> {
  const { invoke } = await import("@tauri-apps/api/core");
  let failure: unknown = new Error("未找到这本漫画的离线缓存");
  if (cookies && navigator.onLine !== false) {
    try {
      const album = await invoke<Album>("api_album", { id: aid, cookies });
      if (!album || typeof album !== "object") throw new Error("漫画详情为空");
      const work = createReadingWork(album, aid);
      void invoke("api_read_offline_cache_upsert_album", {
        aid: work.workId, entryAid: aid, album,
      }).catch(() => undefined);
      return { album, work };
    } catch (error) {
      failure = error;
    }
  }
  const cached = await invoke<CachedAlbum | null>("api_read_offline_cache_get", {
    aid, resolveAlbum: true,
  }).catch(() => null);
  if (!cached?.album) throw failure;
  const work = createReadingWork(cached.album, aid);
  const pageCounts = new Map<string, number>();
  for (const [id, item] of Object.entries(cached.chapters ?? {})) {
    const pages = chapterImagePaths(item.chapter).length;
    if (pages) pageCounts.set(id, pages);
  }
  return { album: cached.album, work: { ...work, offline: true }, pageCounts };
}

export function resumeChapter(data: ReadingAlbum, progress: ReadProgress | null) {
  const chapters = data.work.chapters;
  const resume = chapters.find((chapter) => toNavigationId(chapter.id) === progress?.chapterId);
  const cached = data.pageCounts;
  // Never silently move a saved position to a different chapter on a cache miss.
  if (resume) {
    return { chapter: resume, page: progress?.pageIndex ?? 1 };
  }
  // With no saved position a range download may start several chapters into a work.
  const firstCached = cached && chapters.find((chapter) => cached.has(toNavigationId(chapter.id)));
  return { chapter: firstCached ?? chapters[0], page: 1 };
}

export type OpenReader = (target: ReadingTarget, startPage?: number) => void;

export async function openReaderFromList(
  aid: string, session: Session | null, progress: ReadProgress | null, open: OpenReader,
) {
  const data = await loadReadingAlbum(aid, session?.cookies);
  const latest = latestReadProgress(data.work.aliases, progress);
  const { chapter, page } = resumeChapter(data, latest);
  const target = chapter && createReadingTarget(data.work, chapter);
  if (!target) throw new Error("未找到可阅读的章节");
  open(target, page);
}
