import { memo, useCallback, useEffect, useMemo, useState } from "react";
import { AlertTriangle, Info, RefreshCw } from "lucide-react";
import { ReaderLoadGovernor } from "./loadGovernor";
import PageDownloadRing from "./PageDownloadRing";
import type { PageTransfer } from "./PageDownloadRing";
import type { ProcessedMap, PageTransfers } from "./readerTypes";

type LoadInfoStats = {
  done: number;
  inFlight: number;
  errors: number;
};

export const ReadingLoadInfo = memo(function ReadingLoadInfo(props: {
  imagesLength: number;
  imgBase: string;
  scrambleId: number | null;
  scrambleError: string;
  segmentReady: boolean;
  stats: LoadInfoStats | null;
  loadGovernor: ReaderLoadGovernor;
  inflightPages: number[];
  transfers: PageTransfers;
  errorCount: number;
  onRetryAllErrors: () => void;
}) {
  const [open, setOpen] = useState(false);
  const loadComplete = Boolean(
    props.stats &&
      props.imagesLength > 0 &&
      props.stats.done >= props.imagesLength &&
      props.stats.inFlight === 0 &&
      props.stats.errors === 0,
  );
  useEffect(() => {
    if (open && loadComplete) {
      setOpen(false);
    }
  }, [open, loadComplete]);
  const infoTone = props.errorCount > 0 ? "text-red-200" : loadComplete ? "text-emerald-200" : "text-white";
  return (
    <div className="fixed right-4 top-10 z-40 flex flex-col items-end">
      <button
        type="button"
        className="inline-flex items-center gap-1 rounded-full bg-black/60 px-3 py-1 text-xs text-white shadow-md backdrop-blur"
        onClick={() => setOpen((v) => !v)}
      >
        <Info className={`h-3.5 w-3.5 ${infoTone}`} />
        {loadComplete ? "加载完成" : "载入信息"}
        <ReadingDownloadSpeed loadGovernor={props.loadGovernor} showWhenIdle={!loadComplete} />
        {props.errorCount > 0 ? (
          <span className="ml-2 inline-flex items-center gap-1 rounded-full bg-red-500/90 px-2 py-0.5 text-[10px] font-semibold text-white">
            <AlertTriangle className="h-3 w-3" />
            {props.errorCount}
          </span>
        ) : null}
        <span className="ml-2 opacity-75">{open ? "收起" : "展开"}</span>
      </button>
      {open ? (
        <div className="mt-2 max-w-[85vw] rounded-lg border border-line bg-panel/95 p-3 text-xs text-ink-secondary shadow-lg backdrop-blur">
          <div>共 {props.imagesLength} 张（图片域名：{props.imgBase}）</div>
          {props.scrambleId != null ? <div>scramble_id：{props.scrambleId}</div> : null}
          {props.scrambleError ? <div>scramble获取失败：{props.scrambleError}</div> : null}
          <div>{props.segmentReady ? "已计算分割参数" : "计算分割参数中…"}</div>
          {props.segmentReady && props.stats ? (
            <div>
              已完成 {props.stats.done} · 处理中 {props.stats.inFlight} · 错误{" "}
              {props.stats.errors}
            </div>
          ) : null}
          {props.errorCount > 0 ? (
            <button
              type="button"
              className="mt-2 inline-flex items-center gap-1 rounded-md border border-danger-line bg-danger-soft px-2 py-1 text-xs text-danger hover:bg-danger-hover"
              onClick={props.onRetryAllErrors}
            >
              <RefreshCw className="h-3.5 w-3.5" />
              重试全部错误
            </button>
          ) : null}
          {props.segmentReady && props.inflightPages.length ? (
            <div className="mt-2 flex flex-wrap gap-2" role="group" aria-label="正在加载的图片">
              {props.inflightPages.map((page) => (
                <PageDownloadRing key={page} page={page} transfer={props.transfers[page - 1]} compact />
              ))}
            </div>
          ) : null}
        </div>
      ) : null}
    </div>
  );
});

const ReadingDownloadSpeed = memo(function ReadingDownloadSpeed(props: {
  loadGovernor: ReaderLoadGovernor;
  showWhenIdle: boolean;
}) {
  const { loadGovernor, showWhenIdle } = props;
  const [speed, setSpeed] = useState(() => Math.round(loadGovernor.getDownloadSpeed(performance.now())));
  useEffect(() => {
    const update = () => setSpeed(Math.round(loadGovernor.getDownloadSpeed(performance.now())));
    update();
    const timer = window.setInterval(update, 150);
    return () => window.clearInterval(timer);
  }, [loadGovernor]);
  return showWhenIdle || speed > 0 ? (
    <span className="ml-2 whitespace-nowrap tabular-nums" title="总下载速度">{speed} k/s</span>
  ) : null;
});

export function useInflightTracker() {
  const [inflightPages, setInflightPages] = useState<number[]>([]);
  const [inflightCount, setInflightCount] = useState(0);
  const [transfers, setTransfers] = useState<PageTransfers>({});

  const handleTransferChange = useCallback((index: number, transfer?: PageTransfer) => {
    setTransfers((prev) => {
      const current = prev[index];
      if (!transfer) {
        if (!current) return prev;
        const next = { ...prev };
        delete next[index];
        return next;
      }
      if (current && current.percent === transfer.percent && current.speed === transfer.speed &&
          current.processing === transfer.processing) return prev;
      return { ...prev, [index]: transfer };
    });
  }, []);

  const handleInflightChange = useCallback((pages: number[], count: number) => {
    setInflightCount((prev) => (prev === count ? prev : count));
    setInflightPages((prev) => {
      if (prev.length === pages.length && prev.every((v, i) => v === pages[i])) return prev;
      return pages;
    });
  }, []);

  const inflightSet = useMemo(() => {
    return new Set(inflightPages.map((p) => p - 1));
  }, [inflightPages]);

  const resetInflight = useCallback(() => {
    setInflightCount(0);
    setInflightPages([]);
    setTransfers({});
  }, []);

  return { inflightPages, inflightCount, inflightSet, transfers, handleInflightChange, handleTransferChange, resetInflight };
}

export function useLoadInfoStats(
  processed: ProcessedMap,
  inflightCount: number,
  segmentNums: number[] | null,
) {
  const processedStats = useMemo(() => {
    let done = 0;
    let errors = 0;
    for (const v of Object.values(processed)) {
      if (v.url) done += 1;
      if (v.error) errors += 1;
    }
    return { done, errors };
  }, [processed]);

  const loadInfoStats = useMemo<LoadInfoStats | null>(() => {
    if (!segmentNums) return null;
    return { done: processedStats.done, inFlight: inflightCount, errors: processedStats.errors };
  }, [inflightCount, processedStats, segmentNums]);

  return { loadInfoStats, errorCount: processedStats.errors };
}
