import { createContext, useCallback, useContext, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import { isAuthExpiredError } from "../auth/errors";
import type { Session } from "../auth/session";
import { useToast } from "../components/Toast";
import { getChapterImages } from "../reading/chapterImages";
import { DownloadSpeedWindow } from "../reading/downloadSpeed";
import type { ReaderNetworkProgress } from "../reading/loadGovernor";
import { formatChapterTitle, toNavigationId } from "../reading/navigation";
import type { ChapterNavItem } from "../reading/navigation";

type CacheDownloadRequest = {
  aid: string;
  title: string;
  coverUrl: string;
  album: unknown;
  chapters: ChapterNavItem[];
  single: boolean;
  cookies: Session["cookies"];
  onAuthExpired: () => void;
};

export type CacheDownload = {
  id: string;
  aid: string;
  title: string;
  range: string;
  phase: "preparing" | "downloading" | "stopping" | "completed" | "cancelled" | "failed";
  chapterLabel: string;
  chapterCount: number;
  chaptersDone: number;
  chaptersFailed: number;
  chapterPages: number;
  chapterPagesDone: number;
  pagesCached: number;
  pagesFailed: number;
  downloadedBytes: number;
  error?: string;
};

type RunningDownload = {
  key: string;
  cancelled: boolean;
  bytes: number;
  speed: DownloadSpeedWindow;
};

type CacheDownloadsContextValue = {
  job: CacheDownload | null;
  active: boolean;
  start: (request: CacheDownloadRequest) => boolean;
  cancel: () => void;
  dismiss: () => void;
  getMetrics: () => { speed: number; bytes: number };
};

const CacheDownloadsContext = createContext<CacheDownloadsContextValue | null>(null);
const StopCacheDownloadsContext = createContext<() => void>(() => undefined);

export function CacheDownloadsProvider({ children }: { children: ReactNode }) {
  const { showToast } = useToast();
  const [job, setJob] = useState<CacheDownload | null>(null);
  const running = useRef<RunningDownload | null>(null);
  const sequence = useRef(0);
  const active = job?.phase === "preparing" || job?.phase === "downloading" || job?.phase === "stopping";

  const cancel = useCallback(() => {
    const run = running.current;
    if (!run || run.cancelled) return;
    run.cancelled = true;
    setJob((current) => current && { ...current, phase: "stopping" });
    void import("@tauri-apps/api/core")
      .then(({ invoke }) => invoke("api_read_cancel", { readKey: run.key }))
      .catch(() => undefined);
  }, []);

  const dismiss = useCallback(() => {
    if (!running.current) setJob(null);
  }, []);

  const getMetrics = useCallback(() => {
    const run = running.current;
    return run ? { speed: run.speed.getSpeed(performance.now()), bytes: run.bytes } : { speed: 0, bytes: 0 };
  }, []);

  const start = useCallback((request: CacheDownloadRequest) => {
    if (running.current || request.chapters.length === 0) return false;
    const run: RunningDownload = {
      key: `cache:${Date.now()}:${++sequence.current}`,
      cancelled: false,
      bytes: 0,
      speed: new DownloadSpeedWindow(),
    };
    running.current = run;
    const { aid, chapters } = request;
    let state: CacheDownload = {
      id: run.key,
      aid,
      title: request.title,
      range: request.single ? "" : `从${formatChapterTitle(chapters[0])}开始 · 共 ${chapters.length} 话`,
      phase: "preparing",
      chapterLabel: "",
      chapterCount: chapters.length,
      chaptersDone: 0,
      chaptersFailed: 0,
      chapterPages: 0,
      chapterPagesDone: 0,
      pagesCached: 0,
      pagesFailed: 0,
      downloadedBytes: 0,
    };
    const publish = (update: Partial<CacheDownload>) => {
      state = { ...state, ...update, downloadedBytes: run.bytes };
      setJob(state);
    };
    publish({});

    void (async () => {
      let authExpired = false;
      let fatalError: string | undefined;
      try {
        const { Channel, invoke } = await import("@tauri-apps/api/core");
        if (run.cancelled) return;
        void invoke("api_cover_cache", { url: request.coverUrl }).catch(() => undefined);
        await invoke("api_read_offline_cache_upsert_album", { aid, album: request.album });

        for (const chapter of chapters) {
          if (run.cancelled) break;
          const chapterId = toNavigationId(chapter.id);
          publish({
            phase: "preparing",
            chapterLabel: request.single ? "" : formatChapterTitle(chapter),
            chapterPages: 0,
            chapterPagesDone: 0,
          });
          try {
            const [chapterResult, scrambleResult] = await Promise.allSettled([
              invoke<unknown>("api_chapter", { id: chapterId, cookies: request.cookies, readKey: run.key }),
              invoke<number>("api_chapter_scramble_id", { id: chapterId, readKey: run.key }),
            ]);
            if (run.cancelled) break;
            if (chapterResult.status === "rejected") throw chapterResult.reason;
            const raw = chapterResult.value;
            const scrambleId = scrambleResult.status === "fulfilled" ? scrambleResult.value : 220980;
            const images = getChapterImages(raw, chapterId);
            if (!images.length) throw new Error("章节没有图片数据");
            const segmentNums = await invoke<number[]>("api_segmentation_nums", {
              epsId: chapterId,
              scrambleId,
              pictureNames: images.map(({ pictureName }) => pictureName),
            });
            if (run.cancelled) break;
            await invoke("api_read_offline_cache_upsert_chapter", {
              aid, chapterId, chapter: raw, scrambleId, segmentNums,
            });
            if (run.cancelled) break;
            publish({ phase: "downloading", chapterPages: images.length });

            for (const [index, image] of images.entries()) {
              if (run.cancelled) break;
              const onNetworkProgress = new Channel<ReaderNetworkProgress>((event) => {
                if (running.current !== run || event.phase !== "progress" || event.bytes <= 0) return;
                run.bytes += event.bytes;
                run.speed.record(event.bytes, performance.now());
              });
              try {
                await invoke("api_image_descramble_file", {
                  aid, url: image.url, num: segmentNums[index] ?? 0, readKey: run.key, onNetworkProgress,
                });
                if (!run.cancelled) {
                  publish({ pagesCached: state.pagesCached + 1, chapterPagesDone: index + 1 });
                }
              } catch {
                if (!run.cancelled) {
                  publish({ pagesFailed: state.pagesFailed + 1, chapterPagesDone: index + 1 });
                }
              }
            }
            if (run.cancelled) break;
            publish({ chaptersDone: state.chaptersDone + 1 });
          } catch (error) {
            if (run.cancelled) break;
            if (isAuthExpiredError(error)) throw error;
            publish({ chaptersDone: state.chaptersDone + 1, chaptersFailed: state.chaptersFailed + 1,
              error: error instanceof Error ? error.message : String(error) });
          }
        }
      } catch (error) {
        authExpired = isAuthExpiredError(error);
        fatalError = error instanceof Error ? error.message : String(error);
      } finally {
        const hasFailures = Boolean(fatalError || state.pagesFailed || state.chaptersFailed);
        running.current = null;
        publish({
          phase: run.cancelled ? "cancelled" : hasFailures ? "failed" : "completed",
          error: fatalError ?? state.error,
        });
        if (!run.cancelled) {
          showToast({ ok: !hasFailures, text: hasFailures ? "缓存任务有失败项" : "缓存下载完成" });
        }
        if (authExpired) request.onAuthExpired();
      }
    })();
    return true;
  }, [showToast]);

  const value = useMemo(() => ({ job, active, start, cancel, dismiss, getMetrics }), [job, active, start, cancel, dismiss, getMetrics]);
  return (
    <StopCacheDownloadsContext.Provider value={cancel}>
      <CacheDownloadsContext.Provider value={value}>{children}</CacheDownloadsContext.Provider>
    </StopCacheDownloadsContext.Provider>
  );
}

export function useCacheDownloads() {
  const value = useContext(CacheDownloadsContext);
  if (!value) throw new Error("CacheDownloadsProvider is missing");
  return value;
}

export function useStopCacheDownloads() {
  return useContext(StopCacheDownloadsContext);
}
