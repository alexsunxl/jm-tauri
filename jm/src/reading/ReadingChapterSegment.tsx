import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { Session } from "../auth/session";
import { getImgBase } from "../config/endpoints";
import Loading from "../components/Loading";
import { formatChapterTitle, toNavigationId } from "./navigation";
import type { ChapterNavItem } from "./navigation";
import { ReaderLoadGovernor } from "./loadGovernor";
import type { PageViewport } from "./pageQueue";
import type { ProcessedMap, Ref, ChapterMeta, ReadingSegmentActivity } from "./readerTypes";
import { ReadingScheduler, makeReadKey } from "./ReadingScheduler";
import { ReadingLoadInfo, useInflightTracker, useLoadInfoStats } from "./ReadingLoadInfo";
import { useChapterLoad } from "./useChapterLoad";
import { ReadingImageList } from "./ReadingImageList";

export const ReadingChapterSegment = memo(function ReadingChapterSegment(props: {
  session: Session | null;
  offline?: boolean;
  aid: string;
  chapterItem: ChapterNavItem;
  startPage?: number;
  readTitle: string;
  coverUrl: string;
  effectiveScale: number;
  active: boolean;
  showBoundary: boolean;
  maxConcurrencyRef: Ref<number>;
  loadGovernor: ReaderLoadGovernor;
  onActivity: (activity: ReadingSegmentActivity) => void;
  onPreloadReady: (chapterId: string) => void;
  onRegisterReload: (chapterId: string, reload: (() => Promise<void>) | null) => void;
  sectionRef: (chapterId: string, node: HTMLElement | null) => void;
}) {
  const chapterId = toNavigationId(props.chapterItem.id);
  const chapterTitle = formatChapterTitle(props.chapterItem);
  const [processed, setProcessed] = useState<ProcessedMap>({});
  const processedRef = useRef(processed);
  const objectUrlsByIndex = useRef<Map<number, string>>(new Map());
  const readKeyRef = useRef(makeReadKey(props.aid, chapterId));
  const genRef = useRef(0);
  const leavingRef = useRef(false);
  const {
    inflightPages, inflightCount, inflightSet, transfers, handleInflightChange, handleTransferChange, resetInflight,
  } = useInflightTracker();
  const [pumpToken, setPumpToken] = useState(0);
  const [viewport, setViewport] = useState<PageViewport | null>(null);

  const chapterMeta = useMemo<ChapterMeta>(
    () => ({
      chapterId,
      chapterSort: props.chapterItem.sort != null ? String(props.chapterItem.sort) : undefined,
      chapterName: props.chapterItem.name ?? chapterTitle,
    }),
    [chapterId, chapterTitle, props.chapterItem.name, props.chapterItem.sort],
  );
  const { images, loading, loadError, scrambleId, scrambleError, segmentNums, loadChapter } =
    useChapterLoad({
      aid: props.aid,
      chapterId,
      cookies: props.session?.cookies,
      offline: props.offline,
    });
  const { loadInfoStats, errorCount } = useLoadInfoStats(processed, inflightCount, segmentNums);

  useEffect(() => {
    if (props.active) setPumpToken((value) => value + 1);
  }, [props.active]);

  useLayoutEffect(() => {
    processedRef.current = processed;
  }, [processed]);

  useEffect(() => {
    props.onRegisterReload(chapterId, loadChapter);
    return () => props.onRegisterReload(chapterId, null);
  }, [chapterId, loadChapter, props.onRegisterReload]);

  useEffect(() => {
    readKeyRef.current = makeReadKey(props.aid, chapterId);
    leavingRef.current = false;
    return () => {
      leavingRef.current = true;
      genRef.current += 1;
      resetInflight();
      for (const url of objectUrlsByIndex.current.values()) {
        if (url.startsWith("blob:")) URL.revokeObjectURL(url);
      }
      objectUrlsByIndex.current.clear();
      const readKey = readKeyRef.current;
      void (async () => {
        try {
          const { invoke } = await import("@tauri-apps/api/core");
          await invoke("api_read_cancel", { readKey });
        } catch {
          // ignore segment cancellation failures
        }
      })();
    };
  }, [chapterId, props.aid, resetInflight]);

  const onDecodeError = useCallback((index: number, url: string) => {
    const current = processedRef.current[index];
    if (leavingRef.current || current?.url !== url) return;
    // Retry through the normal queue once, then leave the manual retry action available.
    const next = current.refresh
      ? { ...current, url: undefined, error: "图片无法解码" }
      : { refresh: true, retries: (current.retries ?? 0) + 1 };
    processedRef.current = { ...processedRef.current, [index]: next };
    setProcessed((prev) => ({ ...prev, [index]: next }));
    if (!current.refresh) setPumpToken((value) => value + 1);
  }, []);

  const onRetry = useCallback((index: number) => {
    setProcessed((prev) => {
      const current = prev[index] ?? {};
      return {
        ...prev,
        [index]: { ...current, error: undefined, retries: (current.retries ?? 0) + 1 },
      };
    });
    setPumpToken((value) => value + 1);
  }, []);

  const handleRetryAllErrors = useCallback(() => {
    if (errorCount === 0) return;
    setProcessed((prev) => {
      let changed = false;
      const next: ProcessedMap = { ...prev };
      for (const [key, value] of Object.entries(prev)) {
        if (!value?.error) continue;
        next[Number(key)] = {
          ...value,
          error: undefined,
          retries: (value.retries ?? 0) + 1,
        };
        changed = true;
      }
      return changed ? next : prev;
    });
    setPumpToken((value) => value + 1);
  }, [errorCount]);

  const handleActivePage = useCallback(
    (page: number, total: number) => {
      props.onActivity({ chapterId, chapterTitle, page, total });
    },
    [chapterId, chapterTitle, props.onActivity],
  );

  const handlePreloadReady = useCallback(() => {
    if (props.active) props.onPreloadReady(chapterId);
  }, [chapterId, props.active, props.onPreloadReady]);

  return (
    <section
      ref={(node) => props.sectionRef(chapterId, node)}
      data-reading-chapter={chapterId}
      data-reading-active={props.active ? "true" : "false"}
      className="relative scroll-mt-4"
    >
      {props.showBoundary ? (
        <div className="pointer-events-none sticky top-2 z-20 mb-2 flex justify-center">
          <div className="rounded-full bg-black/60 px-3 py-1 text-xs text-white shadow backdrop-blur">
            {chapterTitle}
          </div>
        </div>
      ) : null}

      <ReadingScheduler
        cacheOnly={!props.session}
        aid={props.aid}
        startPage={props.startPage}
        viewport={viewport}
        images={images}
        segmentNums={segmentNums}
        processedRef={processedRef}
        setProcessed={setProcessed}
        objectUrlsByIndex={objectUrlsByIndex}
        readKeyRef={readKeyRef}
        genRef={genRef}
        leavingRef={leavingRef}
        maxConcurrencyRef={props.maxConcurrencyRef}
        loadGovernor={props.loadGovernor}
        foreground={props.active}
        requestToken={pumpToken}
        resetToken={0}
        onInflightChange={handleInflightChange}
        onTransferChange={handleTransferChange}
      />

      {loading ? (
        <div className="rounded-lg border border-line bg-panel p-3 text-sm text-ink-muted shadow-sm">
          <Loading />
        </div>
      ) : null}

      {!loading && loadError ? (
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-line bg-panel p-3 text-sm text-danger shadow-sm">
          <span role="alert">章节加载失败：{loadError}</span>
          <button
            type="button"
            className="rounded-md border border-danger-line px-2 py-1 hover:bg-danger-soft"
            onClick={() => void loadChapter()}
          >
            重试章节
          </button>
        </div>
      ) : null}

      {props.active && !loading && images.length > 0 ? (
        <ReadingLoadInfo
          imagesLength={images.length}
          imgBase={getImgBase()}
          scrambleId={scrambleId}
          scrambleError={scrambleError}
          segmentReady={Boolean(segmentNums)}
          stats={loadInfoStats}
          loadGovernor={props.loadGovernor}
          inflightPages={inflightPages}
          transfers={transfers}
          errorCount={errorCount}
          onRetryAllErrors={handleRetryAllErrors}
        />
      ) : null}

      <ReadingImageList
        aid={props.aid}
        chapterId={chapterId}
        readTitle={props.readTitle}
        coverUrl={props.coverUrl}
        startPage={props.startPage}
        images={images}
        segmentNums={segmentNums}
        chapterMeta={chapterMeta}
        effectiveScale={props.effectiveScale}
        defaultItemHeight={1060}
        itemGap={0}
        overscan={12}
        processed={processed}
        inflightSet={inflightSet}
        transfers={transfers}
        onRetry={onRetry}
        onDecodeError={onDecodeError}
        onViewportChange={setViewport}
        onActivePage={handleActivePage}
        onPreloadReady={handlePreloadReady}
      />
    </section>
  );
});
