import { memo, useCallback, useEffect, useLayoutEffect, useRef } from "react";
import { RefreshCw } from "lucide-react";
import type { ReadImage } from "./chapterImages";
import type { PageViewport } from "./pageQueue";
import PageDownloadRing from "./PageDownloadRing";
import type { PageTransfer } from "./PageDownloadRing";
import type { ProcessedMap, PageTransfers, ChapterMeta } from "./readerTypes";
import { useReadingProgress } from "./useReadingProgress";
import { useReadingWindow } from "./useReadingWindow";

type ReadingImageListProps = {
  aid: string;
  chapterId: string;
  readTitle?: string;
  coverUrl?: string;
  startPage?: number;
  images: ReadImage[];
  segmentNums: number[] | null;
  chapterMeta: ChapterMeta;
  effectiveScale: number;
  defaultItemHeight: number;
  itemGap: number;
  overscan: number;
  processed: ProcessedMap;
  inflightSet: Set<number>;
  transfers: PageTransfers;
  onRetry: (index: number) => void;
  onDecodeError: (index: number, url: string) => void;
  onViewportChange: (viewport: PageViewport | null) => void;
  onActivePage: (page: number, total: number) => void;
  onPreloadReady: () => void;
};

export const ReadingImageList = memo(function ReadingImageList(props: ReadingImageListProps) {
  const onPageChange = useReadingProgress(props);
  const {
    listRef,
    windowRange,
    viewport,
    currentPage,
    itemBaseHeights,
    setItemBaseHeights,
    heightPrefix,
    totalHeight,
    isViewportActive,
  } = useReadingWindow({
    onPageChange,
    startPage: props.startPage,
    imagesLength: props.images.length,
    effectiveScale: props.effectiveScale,
    defaultItemHeight: props.defaultItemHeight,
    itemGap: props.itemGap,
    overscan: props.overscan,
    resetKey: props.chapterId,
  });

  useLayoutEffect(() => {
    props.onViewportChange(viewport);
  }, [props.onViewportChange, viewport]);

  useEffect(() => {
    if (isViewportActive) props.onActivePage(currentPage, props.images.length);
  }, [currentPage, isViewportActive, props.images.length, props.onActivePage]);

  // Wait for the restored viewport's first image to settle, not the chapter's last page.
  const preloadReady = isViewportActive && (
    itemBaseHeights[currentPage - 1] != null || Boolean(props.processed[currentPage - 1]?.error)
  );
  useEffect(() => {
    if (!preloadReady) return;
    const frame = requestAnimationFrame(props.onPreloadReady);
    return () => cancelAnimationFrame(frame);
  }, [preloadReady, props.onPreloadReady]);

  // Backfilled images above the restored page can change the height of the list.
  // Anchor the visible page, accounting for any scrolling already done by the WebView.
  const pendingMeasure = useRef<{ index: number; top: number } | null>(null);
  useLayoutEffect(() => {
    const anchor = pendingMeasure.current;
    pendingMeasure.current = null;
    if (!anchor || !listRef.current || anchor.index !== viewport?.start) return;
    const delta = listRef.current.getBoundingClientRect().top + heightPrefix[anchor.index] - anchor.top;
    if (Math.abs(delta) >= 1) window.scrollBy({ top: delta, behavior: "instant" });
  }, [heightPrefix, listRef, viewport]);

  const handleMeasured = useCallback(
    (index: number, height: number) => {
      if (isViewportActive && viewport && index < viewport.start && listRef.current &&
          itemBaseHeights[index] !== height && !pendingMeasure.current) {
        pendingMeasure.current = {
          index: viewport.start,
          top: listRef.current.getBoundingClientRect().top + heightPrefix[viewport.start],
        };
      }
      setItemBaseHeights((prev) => (prev[index] === height ? prev : { ...prev, [index]: height }));
    },
    [heightPrefix, isViewportActive, itemBaseHeights, listRef, setItemBaseHeights, viewport],
  );

  return (
    <div className="flex flex-col">
      <div ref={listRef}>
        <div style={{ height: `${heightPrefix[windowRange.start] ?? 0}px` }} />
        {props.images.slice(windowRange.start, windowRange.end).map((img, offset) => {
          const idx = windowRange.start + offset;
          const done = props.processed[idx];
          const isQueued = !done?.url && !done?.error && !props.inflightSet.has(idx);
          const base = itemBaseHeights[idx] ?? props.defaultItemHeight;
          const height = Math.max(1, Math.round(base * props.effectiveScale));
          const num = props.segmentNums?.[idx] ?? 0;
          return (
            <div key={`${idx}-${img.url}`} style={{ paddingBottom: `${props.itemGap}px` }}>
              <ProcessedImage
                src={img.url}
                num={num}
                alt={`p${idx + 1}`}
                index={idx}
                height={height}
                onRetry={props.onRetry}
                onDecodeError={props.onDecodeError}
                onMeasured={handleMeasured}
                processedUrl={props.processed[idx]?.url}
                error={props.processed[idx]?.error}
                retries={props.processed[idx]?.retries}
                isQueued={isQueued}
                transfer={props.transfers[idx]}
              />
            </div>
          );
        })}
        <div
          style={{
            height: `${Math.max(0, totalHeight - (heightPrefix[windowRange.end] ?? 0))}px`,
          }}
        />
      </div>
    </div>
  );
});

const ProcessedImage = memo(function ProcessedImage(props: {
  src: string;
  num: number;
  alt: string;
  index: number;
  height: number;
  onRetry: (index: number) => void;
  onDecodeError: (index: number, url: string) => void;
  onMeasured: (index: number, height: number) => void;
  processedUrl?: string;
  error?: string;
  retries?: number;
  isQueued: boolean;
  transfer?: PageTransfer;
}) {
  const ref = useRef<HTMLDivElement | null>(null);
  const containerClass = props.error
    ? "relative w-full overflow-hidden rounded-md border border-line bg-panel"
    : "relative w-full overflow-hidden bg-panel";
  const containerStyle = { height: `${props.height}px` };

  if (props.error) {
    const retryCount = props.retries ?? 0;
    const retryNote = `重试次数：${retryCount}`;
    return (
      <div ref={ref} className={containerClass} style={containerStyle}>
        <div className="flex h-full w-full flex-col items-center justify-center gap-2 p-3 text-sm text-danger">
          <div>图片加载失败：{props.error}</div>
          <div className="text-xs text-danger">{retryNote}</div>
          <button
            type="button"
            className="inline-flex items-center gap-1 rounded-md border border-danger-line bg-panel px-2 py-1 text-xs text-danger hover:bg-danger-soft"
            onClick={() => props.onRetry(props.index)}
          >
            <RefreshCw className="h-3.5 w-3.5" />
            重试
          </button>
        </div>
      </div>
    );
  }

  const url = props.processedUrl;
  if (!url) {
    return (
      <div
        ref={ref}
        className={containerClass}
        style={containerStyle}
      >
        <div className="flex h-full w-full items-center justify-center p-3 text-sm text-ink-subtle">
          {props.isQueued ? `${props.alt} · 等待加载` : (
            <PageDownloadRing page={props.index + 1} transfer={props.transfer} />
          )}
        </div>
      </div>
    );
  }

  return (
    <div ref={ref} className={containerClass} style={containerStyle}>
      <img
        src={url}
        loading="lazy"
        className="h-full w-full object-contain"
        alt={props.alt}
        draggable={false}
        onDragStart={(e) => e.preventDefault()}
        onError={() => props.onDecodeError(props.index, url)}
        onLoad={(e) => {
          const img = e.currentTarget;
          if (img.naturalWidth && img.naturalHeight) {
            const ratio = img.naturalHeight / img.naturalWidth;
            const width = ref.current?.clientWidth ?? img.clientWidth;
            const next = Math.max(1, Math.round(width * ratio));
            props.onMeasured(props.index, next);
          }
        }}
      />
    </div>
  );
});
