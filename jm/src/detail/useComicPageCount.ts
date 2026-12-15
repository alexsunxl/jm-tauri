import { useEffect, useState } from "react";
import type { Session } from "../auth/session";
import { toNavigationId } from "../reading/navigation";
import type { ReadingAlbum } from "../reading/album";

type ComicExtraEntry = {
  id: string;
  pageCount: number;
  updatedAt: number;
};

function positivePageCount(value: number | string | null | undefined): number | null {
  const count = typeof value === "string" ? Number(value) : value;
  return typeof count === "number" && Number.isSafeInteger(count) && count > 0 ? count : null;
}

export function useComicPageCount(rootAid: string, albumData: ReadingAlbum | undefined, cookies: Session["cookies"]) {
  const album = albumData?.album;
  const isSingle = albumData?.work.kind === "single";
  const usingOfflineAlbum = Boolean(albumData?.work.offline);
  const [comicPageCount, setComicPageCount] = useState<number | null>(null);
  const [comicPageLoading, setComicPageLoading] = useState(false);
  const singleChapterId = isSingle ? toNavigationId(albumData?.work.chapters[0]?.id) || rootAid : "";
  const albumPageCount = positivePageCount(album?.total_photos) ?? albumData?.pageCounts?.get(singleChapterId) ?? null;
  useEffect(() => {
    let cancelled = false;
    const run = async () => {
      if (!isSingle || !rootAid || !singleChapterId) {
        setComicPageCount(null);
        setComicPageLoading(false);
        return;
      }
      setComicPageCount(albumPageCount);
      setComicPageLoading(true);
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        const cached = await invoke<ComicExtraEntry | null>("api_comic_extra_get", { id: rootAid }).catch(() => null);
        if (cancelled) return;
        const cachedCount = positivePageCount(cached?.pageCount);
        if (cachedCount != null) {
          setComicPageCount(cachedCount);
          return;
        }
        if (usingOfflineAlbum) return;
        const count = await invoke<number | null>("api_comic_page_count", {
          id: rootAid,
          chapterId: singleChapterId,
          cookies,
        });
        if (cancelled) return;
        setComicPageCount(positivePageCount(count) ?? albumPageCount);
      } catch {
        if (!cancelled) setComicPageCount(albumPageCount);
      } finally {
        if (!cancelled) setComicPageLoading(false);
      }
    };
    void run();
    return () => {
      cancelled = true;
    };
  }, [albumPageCount, isSingle, cookies, rootAid, singleChapterId, usingOfflineAlbum]);

  return { comicPageCount, comicPageLoading };
}
