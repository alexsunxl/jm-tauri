import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useToast } from "../components/Toast";
import { toNavigationId } from "./navigation";
import type { ChapterNavItem } from "./navigation";
import type { ReadingSegmentActivity } from "./readerTypes";

export function useContinuousReading(props: {
  aid: string;
  chapterId: string;
  chapterTitle: string;
  chapters: ChapterNavItem[];
  onOpenChapter: (chapterId: string, chapterTitle: string) => void;
}, continuousReading: boolean) {
  const sectionRefs = useRef(new Map<string, HTMLElement>());
  const reloadRefs = useRef(new Map<string, () => Promise<void>>());
  const pendingAnchorRef = useRef<{ chapterId: string; top: number } | null>(null);
  const pendingScrollChapterRef = useRef<string | null>(null);
  const { showToast } = useToast();

  const sortedChapters = useMemo(() => {
    const seen = new Set<string>();
    const list = (Array.isArray(props.chapters) ? props.chapters : [])
      .filter((chapter) => {
        const id = toNavigationId(chapter.id);
        if (!id || seen.has(id)) return false;
        seen.add(id);
        return true;
      })
      .sort((a, b) => Number(a.sort ?? 0) - Number(b.sort ?? 0));
    if (!seen.has(props.chapterId)) {
      list.push({ id: props.chapterId, sort: list.length + 1, name: props.chapterTitle });
    }
    return list;
  }, [props.chapterId, props.chapterTitle, props.chapters]);
  const hasMultipleChapters = sortedChapters.length > 1;

  const chapterSignature = useMemo(
    () => sortedChapters.map((chapter) => toNavigationId(chapter.id)).join("\u0000"),
    [sortedChapters],
  );
  const routeChapterIndex = useMemo(
    () =>
      Math.max(
        0,
        sortedChapters.findIndex((chapter) => toNavigationId(chapter.id) === props.chapterId),
      ),
    [props.chapterId, sortedChapters],
  );
  const [segmentIndices, setSegmentIndices] = useState<number[]>(() => [routeChapterIndex]);
  const segmentIndicesRef = useRef(segmentIndices);
  const preloadReadyChapterRef = useRef<string | null>(null);
  const [activeActivity, setActiveActivity] = useState<ReadingSegmentActivity>({
    chapterId: props.chapterId,
    chapterTitle: props.chapterTitle,
    page: 1,
    total: 0,
  });

  const chapterWindow = useCallback(
    (centerIndex: number) => {
      const start = Math.max(0, centerIndex - 1);
      const end = Math.min(sortedChapters.length - 1, centerIndex + 1);
      const next: number[] = [];
      for (let index = start; index <= end; index += 1) next.push(index);
      return next;
    },
    [sortedChapters.length],
  );

  const commitSegmentIndices = useCallback((next: number[], anchorChapterId?: string) => {
    const prev = segmentIndicesRef.current;
    if (prev.length === next.length && prev.every((value, index) => value === next[index])) return;
    if (anchorChapterId) {
      const node = sectionRefs.current.get(anchorChapterId);
      if (node) {
        pendingAnchorRef.current = {
          chapterId: anchorChapterId,
          top: node.getBoundingClientRect().top,
        };
      }
    }
    segmentIndicesRef.current = next;
    setSegmentIndices(next);
  }, []);

  useLayoutEffect(() => {
    const scrollChapter = pendingScrollChapterRef.current;
    if (scrollChapter) {
      const node = sectionRefs.current.get(scrollChapter);
      if (node) {
        pendingScrollChapterRef.current = null;
        pendingAnchorRef.current = null;
        node.scrollIntoView({ behavior: "smooth", block: "start" });
      }
      return;
    }

    const anchor = pendingAnchorRef.current;
    if (!anchor) return;
    pendingAnchorRef.current = null;
    const node = sectionRefs.current.get(anchor.chapterId);
    if (!node) return;
    const delta = node.getBoundingClientRect().top - anchor.top;
    if (Math.abs(delta) >= 1) window.scrollBy({ top: delta, left: 0, behavior: "auto" });
  }, [segmentIndices]);

  const routeKey = props.aid + "\u0000" + props.chapterId + "\u0000" + chapterSignature;
  const previousRouteKeyRef = useRef(routeKey);
  // Keep the active segment and its loading bar in sync before the next paint.
  useLayoutEffect(() => {
    if (previousRouteKeyRef.current === routeKey) return;
    previousRouteKeyRef.current = routeKey;
    const next = [routeChapterIndex];
    preloadReadyChapterRef.current = null;
    pendingAnchorRef.current = null;
    pendingScrollChapterRef.current = null;
    segmentIndicesRef.current = next;
    setSegmentIndices(next);
    setActiveActivity({
      chapterId: props.chapterId,
      chapterTitle: props.chapterTitle,
      page: 1,
      total: 0,
    });
    window.scrollTo({ top: 0, behavior: "instant" as ScrollBehavior });
  }, [
    props.chapterId,
    props.chapterTitle,
    routeChapterIndex,
    routeKey,
  ]);

  const previousContinuousReadingRef = useRef(continuousReading);
  useEffect(() => {
    if (previousContinuousReadingRef.current === continuousReading) return;
    previousContinuousReadingRef.current = continuousReading;
    if (continuousReading) return;
    preloadReadyChapterRef.current = null;
    const activeIndex = sortedChapters.findIndex(
      (chapter) => toNavigationId(chapter.id) === activeActivity.chapterId,
    );
    if (activeIndex < 0) return;
    commitSegmentIndices([activeIndex], activeActivity.chapterId);
  }, [
    activeActivity.chapterId,
    commitSegmentIndices,
    continuousReading,
    sortedChapters,
  ]);

  const handleSectionRef = useCallback((chapterId: string, node: HTMLElement | null) => {
    if (node) sectionRefs.current.set(chapterId, node);
    else sectionRefs.current.delete(chapterId);
  }, []);

  const handleRegisterReload = useCallback(
    (chapterId: string, reload: (() => Promise<void>) | null) => {
      if (reload) reloadRefs.current.set(chapterId, reload);
      else reloadRefs.current.delete(chapterId);
    },
    [],
  );

  const handleSegmentActivity = useCallback(
    (activity: ReadingSegmentActivity) => {
      setActiveActivity((prev) =>
        prev.chapterId === activity.chapterId &&
        prev.chapterTitle === activity.chapterTitle &&
        prev.page === activity.page &&
        prev.total === activity.total
          ? prev
          : activity,
      );
    },
    [],
  );

  const handlePreloadReady = useCallback(
    (chapterId: string) => {
      if (!continuousReading || preloadReadyChapterRef.current === chapterId) return;
      const activeIndex = sortedChapters.findIndex(
        (chapter) => toNavigationId(chapter.id) === chapterId,
      );
      if (activeIndex < 0) return;
      // On entry, only append the next chapter. Prepending an unloaded previous
      // chapter would move the restored position as its images arrive.
      const next =
        preloadReadyChapterRef.current == null && chapterId === props.chapterId
          ? chapterWindow(activeIndex).filter((index) => index >= activeIndex)
          : chapterWindow(activeIndex);
      preloadReadyChapterRef.current = chapterId;
      commitSegmentIndices(next, chapterId);
    },
    [chapterWindow, commitSegmentIndices, continuousReading, props.chapterId, sortedChapters],
  );

  const activeChapterIndex = useMemo(
    () =>
      sortedChapters.findIndex(
        (chapter) => toNavigationId(chapter.id) === activeActivity.chapterId,
      ),
    [activeActivity.chapterId, sortedChapters],
  );
  // HashRouter can update the URL before React commits the new chapter.
  // Resolve rapid key presses from the latest requested chapter in that gap.
  const requestedChapter = useRef<string | null>(null);
  useLayoutEffect(() => {
    requestedChapter.current = null;
  }, [routeKey, continuousReading]);
  const adjacentChapter = useCallback((step: -1 | 1) => {
    const index = requestedChapter.current == null
      ? activeChapterIndex
      : sortedChapters.findIndex((chapter) => toNavigationId(chapter.id) === requestedChapter.current);
    return index < 0 ? undefined : sortedChapters[index + step];
  }, [activeChapterIndex, sortedChapters]);
  const nextChapter =
    activeChapterIndex >= 0 && activeChapterIndex < sortedChapters.length - 1
      ? sortedChapters[activeChapterIndex + 1]
      : null;

  const handleOpenChapter = useCallback(
    (chapterId: string, chapterTitle: string, feedbackText?: string) => {
      const targetIndex = sortedChapters.findIndex(
        (chapter) => toNavigationId(chapter.id) === chapterId,
      );
      if (targetIndex < 0 || !continuousReading) {
        requestedChapter.current = targetIndex < 0 ? null : chapterId;
        showToast({
          ok: true,
          text: feedbackText ?? "正在切换到 " + chapterTitle,
          durationMs: 1200,
        });
        props.onOpenChapter(chapterId, chapterTitle);
        return;
      }

      showToast({
        ok: true,
        text: feedbackText ?? "正在滚动到 " + chapterTitle,
        durationMs: 1200,
      });
      const node = sectionRefs.current.get(chapterId);
      if (node) {
        node.scrollIntoView({ behavior: "smooth", block: "start" });
        return;
      }
      pendingScrollChapterRef.current = chapterId;
      commitSegmentIndices(chapterWindow(targetIndex));
    },
    [
      chapterWindow,
      commitSegmentIndices,
      continuousReading,
      props.onOpenChapter,
      showToast,
      sortedChapters,
    ],
  );

  const handleRefresh = useCallback(async () => {
    const reload = reloadRefs.current.get(activeActivity.chapterId);
    if (reload) await reload();
  }, [activeActivity.chapterId]);

  return {
    routeKey,
    sortedChapters,
    hasMultipleChapters,
    activeActivity,
    adjacentChapter,
    nextChapter,
    segmentIndices,
    handleOpenChapter,
    handlePreloadReady,
    handleSegmentActivity,
    handleSectionRef,
    handleRegisterReload,
    handleRefresh,
  };
}
