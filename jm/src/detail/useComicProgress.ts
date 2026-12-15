import { useCallback, useEffect, useMemo, useState } from "react";
import { useToast } from "../components/Toast";
import { clearReadProgressAliases, coalesceReadProgress, getReadProgress } from "../reading/progress";
import type { ReadProgress } from "../reading/progress";
import { createReadingTarget, toNavigationId } from "../reading/navigation";
import { resumeChapter } from "../reading/album";
import type { ReadingAlbum, OpenReader } from "../reading/album";
import type { ReadingWork } from "../reading/navigation";

export function useComicProgress(props: {
  aid: string;
  albumData: ReadingAlbum | undefined;
  readingWork: ReadingWork;
  coverUrl: string;
  onOpenReader: OpenReader;
}) {
  const { albumData, readingWork, coverUrl } = props;
  const { chapters } = readingWork;
  const album = albumData?.album;
  const rootAid = readingWork.workId || props.aid;
  const { showToast } = useToast();
  const [progress, setProgress] = useState<ReadProgress | null>(() => getReadProgress(props.aid));
  useEffect(() => {
    setProgress(getReadProgress(props.aid));
  }, [props.aid]);

  useEffect(() => {
    if (!album || !rootAid) return;
    try {
      const result = coalesceReadProgress(rootAid, readingWork.aliases, {
        title: album.name,
        coverUrl,
      });
      setProgress(result.progress);
      if (!result.progress) return;
      void (async () => {
        try {
          const { invoke } = await import("@tauri-apps/api/core");
          await invoke("api_read_progress_upsert", { entry: result.progress });
          await Promise.all(
            result.removedAids.map((aid) => invoke("api_read_progress_clear", { aid })),
          );
        } catch {
          // ignore native progress migration failures
        }
      })();
    } catch {
      // ignore unavailable localStorage
    }
  }, [album, coverUrl, readingWork.aliases, rootAid]);

  const openChapter = useCallback(
    (chapter: (typeof chapters)[number], startPage = 1) => {
      const target = createReadingTarget(readingWork, chapter);
      if (!target) return;
      props.onOpenReader(target, startPage);
    },
    [props.onOpenReader, readingWork],
  );

  const progressChapter = useMemo(() => {
    if (!progress?.chapterId) return null;
    return chapters.find((chapter) => toNavigationId(chapter.id) === progress.chapterId) ?? null;
  }, [chapters, progress?.chapterId]);

  const startOrResumeReading = useCallback(() => {
    if (!albumData) return;
    const { chapter, page } = resumeChapter(albumData, progress);
    if (chapter) openChapter(chapter, page);
  }, [albumData, openChapter, progress]);

  const clearProgress = useCallback(() => {
    try {
      clearReadProgressAliases(readingWork.aliases);
      setProgress(null);
      void (async () => {
        try {
          const { invoke } = await import("@tauri-apps/api/core");
          await Promise.all(
            readingWork.aliases.map((aid) => invoke("api_read_progress_clear", { aid })),
          );
        } catch {
          // ignore
        }
      })();
      showToast({ ok: true, text: "已清除阅读记录" });
    } catch {
      showToast({ ok: false, text: "清除失败（localStorage不可用）" });
    }
  }, [readingWork.aliases, showToast]);

  return { progress, progressChapter, openChapter, startOrResumeReading, clearProgress };
}
