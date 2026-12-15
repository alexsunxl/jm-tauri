import { useEffect, useMemo, useRef, useState } from "react";
import type { PageViewport } from "./pageQueue";

export function useReadingWindow(params: {
  startPage?: number;
  imagesLength: number;
  effectiveScale: number;
  defaultItemHeight: number;
  itemGap: number;
  overscan: number;
  onPageChange: (page: number) => void;
  resetKey: string;
}) {
  const listRef = useRef<HTMLDivElement | null>(null);
  const [windowRange, setWindowRange] = useState<{ start: number; end: number }>(() => ({
    start: 0,
    end: 0,
  }));
  const [currentPage, setCurrentPage] = useState(1);
  const [viewport, setViewport] = useState<PageViewport | null>(null);
  const [isViewportActive, setIsViewportActive] = useState(false);
  const [itemBaseHeights, setItemBaseHeights] = useState<Record<number, number>>({});
  const pageIndexRef = useRef<number | null>(null);
  const initialScrollDoneRef = useRef(false);
  const viewportActiveRef = useRef(false);

  const heightPrefix = useMemo(() => {
    const prefix = new Array(params.imagesLength + 1);
    prefix[0] = 0;
    for (let i = 0; i < params.imagesLength; i += 1) {
      const base = itemBaseHeights[i] ?? params.defaultItemHeight;
      const scaled = Math.max(1, Math.round(base * params.effectiveScale));
      prefix[i + 1] = prefix[i] + scaled + params.itemGap;
    }
    return prefix;
  }, [itemBaseHeights, params.defaultItemHeight, params.effectiveScale, params.imagesLength, params.itemGap]);

  const totalHeight = heightPrefix[params.imagesLength] ?? 0;

  useEffect(() => {
    setItemBaseHeights({});
    setWindowRange({ start: 0, end: 0 });
    setViewport(null);
    setCurrentPage(1);
    setIsViewportActive(false);
    viewportActiveRef.current = false;
    initialScrollDoneRef.current = false;
  }, [params.resetKey]);

  useEffect(() => {
    let raf = 0;
    const recompute = () => {
      if (raf) cancelAnimationFrame(raf);
      raf = requestAnimationFrame(() => {
        if (!initialScrollDoneRef.current) return;
        const total = params.imagesLength;
        if (!total) {
          setWindowRange({ start: 0, end: 0 });
          return;
        }
        const el = listRef.current;
        if (!el) {
          setWindowRange({ start: 0, end: Math.min(total, params.overscan * 2) });
          return;
        }
        const rect = el.getBoundingClientRect();
        const listTop = rect.top + window.scrollY;
        const y = window.scrollY;
        const viewportH = window.innerHeight;
        const visibleTop = Math.max(0, y - listTop);
        const visibleBottom = Math.max(0, y + viewportH - listTop);
        const listBottom = listTop + totalHeight;
        const viewportCenter = y + viewportH / 2;
        const active = viewportCenter >= listTop && viewportCenter < listBottom;
        const becameActive = active && !viewportActiveRef.current;
        viewportActiveRef.current = active;
        setIsViewportActive((prev) => (prev === active ? prev : active));

        const findIndex = (offset: number) => {
          let lo = 0;
          let hi = total;
          while (lo < hi) {
            const mid = Math.floor((lo + hi) / 2);
            if (heightPrefix[mid + 1] <= offset) {
              lo = mid + 1;
            } else {
              hi = mid;
            }
          }
          return Math.min(total - 1, Math.max(0, lo));
        };

        const startIdx = findIndex(visibleTop);
        const endIdx = findIndex(Math.max(0, Math.ceil(visibleBottom) - 1));
        const first = visibleTop >= totalHeight ? total : startIdx;
        const after = visibleBottom <= 0 ? 0 : endIdx + 1;
        setViewport((prev) => {
          if (prev?.start === first && prev.end === after) return prev;
          const reverse = prev && prev.start !== first ? first < prev.start : prev?.reverse ?? false;
          return { start: first, end: after, reverse };
        });
        let start = Math.max(0, startIdx - params.overscan);
        let end = Math.min(total, endIdx + params.overscan + 1);
        if (end <= start) end = Math.min(total, start + 1);
        setWindowRange((prev) => (prev.start === start && prev.end === end ? prev : { start, end }));

        const nextPage = startIdx + 1;
        if (active && (becameActive || nextPage !== pageIndexRef.current)) {
          pageIndexRef.current = nextPage;
          setCurrentPage(nextPage);
          params.onPageChange(nextPage);
        }
      });
    };

    recompute();
    window.addEventListener("scroll", recompute, { passive: true });
    window.addEventListener("resize", recompute);
    return () => {
      if (raf) cancelAnimationFrame(raf);
      window.removeEventListener("scroll", recompute);
      window.removeEventListener("resize", recompute);
    };
  }, [
    heightPrefix,
    params.imagesLength,
    params.overscan,
    params.onPageChange,
    totalHeight,
  ]);

  useEffect(() => {
    if (initialScrollDoneRef.current) return;
    if (params.imagesLength === 0) return;
    if (!listRef.current) return;
    const targetIndex = Math.min(params.imagesLength - 1, Math.max(0, (params.startPage ?? 1) - 1));
    const offset = heightPrefix[targetIndex] ?? 0;
    const listTop = (listRef.current?.getBoundingClientRect().top ?? 0) + window.scrollY;
    initialScrollDoneRef.current = true;
    if (targetIndex > 0) {
      window.scrollTo({ top: listTop + offset, behavior: "instant" as ScrollBehavior });
    }
  }, [heightPrefix, params.imagesLength, params.startPage]);

  return {
    listRef,
    windowRange,
    viewport,
    currentPage,
    itemBaseHeights,
    setItemBaseHeights,
    heightPrefix,
    totalHeight,
    isViewportActive,
  };
}
