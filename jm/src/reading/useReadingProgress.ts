import { useCallback, useEffect, useRef } from "react";
import { upsertReadProgress } from "./progress";
import type { ReadProgress } from "./progress";
import type { ChapterMeta } from "./readerTypes";

export function useReadingProgress(params: {
  aid: string;
  readTitle?: string;
  coverUrl?: string;
  chapterMeta: ChapterMeta;
}) {
  const { aid, readTitle, coverUrl, chapterMeta } = params;
  const savePageTimerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (savePageTimerRef.current) window.clearTimeout(savePageTimerRef.current);
    };
  }, []);

  return useCallback((nextPage: number) => {
    if (savePageTimerRef.current) window.clearTimeout(savePageTimerRef.current);
    savePageTimerRef.current = window.setTimeout(async () => {
      const entry: ReadProgress = {
        aid,
        updatedAt: Date.now(),
        title: readTitle,
        coverUrl,
        ...chapterMeta,
        pageIndex: nextPage,
      };
      try {
        upsertReadProgress(entry);
        const { invoke } = await import("@tauri-apps/api/core");
        await invoke("api_read_progress_upsert", { entry });
      } catch {
        // Keep reading even if local storage or the native database is unavailable.
      }
    }, 400);
  }, [aid, readTitle, coverUrl, chapterMeta]);
}
