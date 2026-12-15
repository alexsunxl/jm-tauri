import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { Session } from "../auth/session";
import { chapterImagePaths, getChapterImages } from "./chapterImages";

type Chapter = {
  id: string | number;
  name?: string;
  series?: Array<{ id: string | number; sort?: string | number; name?: string }>;
  images?: string[];
};

type OfflineChapterMeta = {
  chapter?: Chapter | null;
  scrambleId?: number | null;
  segmentNums?: number[];
  updatedAt?: number;
};

type OfflineCacheMeta = {
  aid: string;
  album?: unknown | null;
  chapters?: Record<string, OfflineChapterMeta>;
  updatedAt?: number;
};

export function useChapterLoad(params: {
  aid: string;
  chapterId: string;
  cookies?: Session["cookies"];
  offline?: boolean;
}) {
  const [chapter, setChapter] = useState<Chapter | null>(null);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState("");
  const [scrambleId, setScrambleId] = useState<number | null>(null);
  const [scrambleError, setScrambleError] = useState<string>("");
  const [segmentNums, setSegmentNums] = useState<number[] | null>(null);
  const chapterLoadToken = useRef(0);

  const images = useMemo(() => getChapterImages(chapter, params.chapterId), [chapter, params.chapterId]);

  const loadChapter = useCallback(async () => {
    const token = ++chapterLoadToken.current;
    setLoading(true);
    setLoadError("");
    const cacheOnly = !params.cookies || navigator.onLine === false;
    const preferCache = params.offline || cacheOnly;
    const restore = async () => {
      const { invoke } = await import("@tauri-apps/api/core");
      const cached = await invoke<OfflineCacheMeta | null>("api_read_offline_cache_get", {
        aid: params.aid,
      }).catch(() => null);
      if (token !== chapterLoadToken.current) return true;
      const entry = cached?.chapters?.[params.chapterId];
      if (!entry?.chapter || !chapterImagePaths(entry.chapter).length) return false;
      setChapter(entry.chapter);
      setScrambleId(entry.scrambleId ?? 220980);
      setSegmentNums(entry.segmentNums?.length ? entry.segmentNums : null);
      return true;
    };
    try {
      if (preferCache && (await restore())) return;
      if (cacheOnly) throw new Error("当前章节没有可用的离线缓存");
      const { invoke } = await import("@tauri-apps/api/core");
      const [raw, scramble] = await Promise.all([
        invoke<Chapter>("api_chapter", {
          id: params.chapterId,
          cookies: params.cookies,
        }),
        invoke<number>("api_chapter_scramble_id", { id: params.chapterId }).catch((e) => {
          const msg = e instanceof Error ? e.message : String(e);
          if (token === chapterLoadToken.current) setScrambleError(msg);
          return 220980;
        }),
      ]);
      if (token !== chapterLoadToken.current) return;
      if (chapterImagePaths(raw).length === 0) {
        throw new Error("章节接口未返回可用的图片列表");
      }
      setChapter(raw);
      setScrambleId(scramble);
      setSegmentNums(null);
      void invoke("api_read_offline_cache_upsert_chapter", {
        aid: params.aid,
        chapterId: params.chapterId,
        chapter: raw,
        scrambleId: scramble,
        segmentNums: [],
      }).catch(() => {
        // ignore offline metadata write failures
      });
    } catch (e) {
      if (token !== chapterLoadToken.current) return;
      if (!preferCache && (await restore())) return;
      if (token !== chapterLoadToken.current) return;
      const msg = e instanceof Error ? e.message : String(e);
      setLoadError(msg || "无法读取章节");
      setChapter(null);
      setScrambleId(null);
      setSegmentNums(null);
    } finally {
      if (token === chapterLoadToken.current) setLoading(false);
    }
  }, [params.aid, params.chapterId, params.cookies, params.offline]);

  useEffect(() => {
    setChapter(null);
    setScrambleId(null);
    setScrambleError("");
    setSegmentNums(null);
  }, [params.chapterId]);

  useEffect(() => {
    void loadChapter();
  }, [loadChapter]);

  useEffect(() => {
    if (!images.length || scrambleId == null) return;
    if (segmentNums?.length === images.length) return;
    let cancelled = false;
    const run = async () => {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        const nums = await invoke<number[]>("api_segmentation_nums", {
          epsId: params.chapterId,
          scrambleId,
          pictureNames: images.map((i) => i.pictureName),
        });
        if (cancelled) return;
        setSegmentNums(nums);
        if (chapter) {
          void invoke("api_read_offline_cache_upsert_chapter", {
            aid: params.aid,
            chapterId: params.chapterId,
            chapter,
            scrambleId,
            segmentNums: nums,
          }).catch(() => {
            // ignore offline metadata write failures
          });
        }
      } catch {
        if (cancelled) return;
        setSegmentNums(images.map(() => 0));
      }
    };
    void run();
    return () => {
      cancelled = true;
    };
  }, [chapter, images, params.aid, params.chapterId, scrambleId, segmentNums]);

  return { images, loading, loadError, scrambleId, scrambleError, segmentNums, loadChapter };
}
