import { memo, useCallback, useEffect, useRef } from "react";
import type { Dispatch, SetStateAction } from "react";
import type { ReadImage } from "./chapterImages";
import { getReaderTransferSpeed, ReaderLoadGovernor, READER_TRANSFER_SPEED_STALE_MS } from "./loadGovernor";
import type { ReaderNetworkProgress } from "./loadGovernor";
import { nextPages } from "./pageQueue";
import type { PageViewport } from "./pageQueue";
import type { PageTransfer } from "./PageDownloadRing";
import type { ProcessedMap, Ref } from "./readerTypes";

type ReadingSchedulerProps = {
  aid: string;
  cacheOnly: boolean;
  startPage?: number;
  viewport: PageViewport | null;
  images: ReadImage[];
  segmentNums: number[] | null;
  processedRef: Ref<ProcessedMap>;
  setProcessed: Dispatch<SetStateAction<ProcessedMap>>;
  objectUrlsByIndex: Ref<Map<number, string>>;
  readKeyRef: Ref<string>;
  genRef: Ref<number>;
  leavingRef: Ref<boolean>;
  maxConcurrencyRef: Ref<number>;
  loadGovernor: ReaderLoadGovernor;
  foreground: boolean;
  requestToken: number;
  resetToken: number;
  onInflightChange: (pages: number[], count: number) => void;
  onTransferChange: (index: number, transfer?: PageTransfer) => void;
};

export function makeReadKey(aid: string, chapterId: string) {
  const base = `${aid}-${chapterId}-${Date.now()}`;
  try {
    // webview should support crypto, but keep fallback.
    const rand = globalThis.crypto?.randomUUID?.() ?? Math.random().toString(16).slice(2);
    return `${base}-${rand}`;
  } catch {
    return `${base}-${Math.random().toString(16).slice(2)}`;
  }
}

export const ReadingScheduler = memo(function ReadingScheduler(props: ReadingSchedulerProps) {
  const ownerRef = useRef(makeReadKey(props.aid, "scheduler"));
  const inFlight = useRef<Set<number>>(new Set());
  const pumpScheduled = useRef<number | null>(null);
  const pumpFnRef = useRef<(() => void) | null>(null);
  const imagesRef = useRef<ReadImage[]>(props.images);
  const segmentNumsRef = useRef<number[] | null>(props.segmentNums);
  const rampLimitRef = useRef(1);
  const additiveCounterRef = useRef(0);

  useEffect(() => {
    imagesRef.current = props.images;
  }, [props.images]);

  useEffect(() => {
    segmentNumsRef.current = props.segmentNums;
  }, [props.segmentNums]);

  const emitInflight = useCallback(() => {
    const total = imagesRef.current.length;
    const count = inFlight.current.size;
    if (total === 0 || count === 0) {
      props.onInflightChange([], count);
      return;
    }
    const pages: number[] = [];
    inFlight.current.forEach((idx) => {
      if (idx < 0 || idx >= total) return;
      pages.push(idx + 1);
    });
    pages.sort((a, b) => a - b);
    props.onInflightChange(pages, count);
  }, [props.onInflightChange]);

  const clearPump = useCallback(() => {
    if (pumpScheduled.current != null) {
      window.clearTimeout(pumpScheduled.current);
      pumpScheduled.current = null;
    }
  }, []);

  useEffect(() => {
    inFlight.current.clear();
    clearPump();
    imagesRef.current = [];
    segmentNumsRef.current = null;
    rampLimitRef.current = 1;
    additiveCounterRef.current = 0;
    emitInflight();
  }, [props.resetToken, clearPump, emitInflight]);

  useEffect(() => {
    emitInflight();
  }, [props.segmentNums, props.images.length, emitInflight]);

  useEffect(() => {
    return () => {
      clearPump();
      inFlight.current.clear();
    };
  }, [clearPump]);

  const schedulePump = useCallback(() => {
    if (props.leavingRef.current) return;
    if (pumpScheduled.current != null) return;
    pumpScheduled.current = window.setTimeout(() => {
      pumpScheduled.current = null;
      pumpFnRef.current?.();
    }, 0);
  }, [props.leavingRef]);

  const clampRampLimit = useCallback(() => {
    const configuredMax = Math.max(1, props.maxConcurrencyRef.current);
    if (!props.loadGovernor.isParallel) {
      rampLimitRef.current = 1;
      additiveCounterRef.current = 0;
    }
    if (rampLimitRef.current > configuredMax) {
      rampLimitRef.current = configuredMax;
    }
    if (rampLimitRef.current < 1) {
      rampLimitRef.current = 1;
    }
    return configuredMax;
  }, [props.loadGovernor, props.maxConcurrencyRef]);

  const increaseRampLimit = useCallback(() => {
    const configuredMax = clampRampLimit();
    if (!props.loadGovernor.isParallel) return false;
    const prev = rampLimitRef.current;
    if (prev >= configuredMax) return false;
    const threshold = Math.min(configuredMax, 4);
    if (prev < threshold) {
      rampLimitRef.current = Math.min(configuredMax, Math.max(1, prev * 2));
      additiveCounterRef.current = 0;
      return rampLimitRef.current !== prev;
    }

    additiveCounterRef.current += 1;
    if (additiveCounterRef.current >= prev) {
      rampLimitRef.current = Math.min(configuredMax, prev + 1);
      additiveCounterRef.current = 0;
    }
    return rampLimitRef.current !== prev;
  }, [clampRampLimit, props.loadGovernor]);

  const decreaseRampLimit = useCallback(() => {
    const configuredMax = clampRampLimit();
    const prev = rampLimitRef.current;
    rampLimitRef.current = Math.max(1, Math.min(configuredMax, Math.floor(prev / 2)));
    additiveCounterRef.current = 0;
    return rampLimitRef.current !== prev;
  }, [clampRampLimit]);

  const pump = useCallback(async () => {
    if (props.leavingRef.current) return;
    const configuredMax = clampRampLimit();
    const maxConcurrency = props.foreground
      ? Math.max(1, Math.min(configuredMax, rampLimitRef.current))
      : 1;

    const currentSegs = segmentNumsRef.current;
    const currentImages = imagesRef.current;
    if (!currentSegs?.length || currentSegs.length !== currentImages.length) {
      props.loadGovernor.setDemand(ownerRef.current, undefined);
      return;
    }
    const initial = Math.min(currentImages.length - 1, Math.max(0, (props.startPage ?? 1) - 1));
    const viewport = props.viewport ?? {
      start: initial, end: props.foreground ? initial + 1 : initial, reverse: false,
    };
    const available = maxConcurrency - inFlight.current.size;
    const pages = nextPages(
      currentImages.length, viewport, props.foreground, Math.max(1, available),
      (index) => {
        const page = props.processedRef.current[index];
        return !page?.url && !page?.error && !inFlight.current.has(index);
      },
    );
    props.loadGovernor.setDemand(ownerRef.current, pages[0]?.priority);
    if (available <= 0) return;
    const gen = props.genRef.current;
    for (const { index: idx, priority } of pages) {
      const requestId = `${props.readKeyRef.current}:${gen}:${idx}`;
      if (!props.loadGovernor.tryAcquire(requestId, priority, configuredMax, performance.now())) break;
      inFlight.current.add(idx);
      emitInflight();
      (async () => {
        let needBackoff = false;
        let shouldRampUp = false;
        let downloaded = 0;
        let totalBytes: number | undefined;
        let speedTimer: number | undefined;
        let settled = false;
        try {
          if (props.leavingRef.current) return;
          const segs = segmentNumsRef.current;
          const imgs = imagesRef.current;
          const img = imgs[idx];
          if (!img) return;
          const num = Math.max(1, segs?.[idx] ?? 1);
          const { invoke, convertFileSrc, Channel } = await import("@tauri-apps/api/core");
          if (props.leavingRef.current || gen !== props.genRef.current) return;
          const onNetworkProgress = new Channel<ReaderNetworkProgress>((event) => {
            props.loadGovernor.report(requestId, event, performance.now());
            if (settled || props.leavingRef.current || gen !== props.genRef.current) return;
            window.clearTimeout(speedTimer);
            if (event.phase === "end") {
              props.onTransferChange(idx, event.complete ? { percent: 100, speed: 0, processing: true } : undefined);
              return;
            }
            if (event.totalBytes && Number.isFinite(event.totalBytes) && event.totalBytes > 0) {
              totalBytes = event.totalBytes;
            }
            if (event.phase === "progress") downloaded += event.bytes;
            const percent = totalBytes ? Math.min(100, (downloaded / totalBytes) * 100) : undefined;
            const speed = getReaderTransferSpeed(event);
            props.onTransferChange(idx, { percent, speed });
            if (speed > 0) {
              speedTimer = window.setTimeout(() => {
                if (!settled && !props.leavingRef.current && gen === props.genRef.current) {
                  props.onTransferChange(idx, { percent, speed: 0 });
                }
              }, READER_TRANSFER_SPEED_STALE_MS);
            }
          });
          const previous = props.processedRef.current[idx];
          const fileOrUrl = await invoke<string>("api_image_descramble_file", {
            url: img.url,
            num,
            aid: props.aid,
            readKey: props.readKeyRef.current,
            forceRefresh: previous?.refresh === true,
            cacheOnly: props.cacheOnly || navigator.onLine === false,
            onNetworkProgress,
          });
          if (props.leavingRef.current) return;
          if (gen !== props.genRef.current) return;
          const src = fileOrUrl.startsWith("http")
            ? fileOrUrl
            : convertFileSrc(fileOrUrl, "jmcache");
          const objectUrl = previous?.refresh && !src.startsWith("data:") && !src.startsWith("blob:")
            ? src + (src.includes("?") ? "&" : "?") + "refresh=" + Date.now()
            : src;
          const prevUrl = props.objectUrlsByIndex.current.get(idx);
          if (prevUrl?.startsWith("blob:")) URL.revokeObjectURL(prevUrl);
          props.objectUrlsByIndex.current.set(idx, objectUrl);
          const result = { ...previous, url: objectUrl };
          props.processedRef.current = { ...props.processedRef.current, [idx]: result };
          props.setProcessed((prev) => ({ ...prev, [idx]: result }));
          shouldRampUp = true;
        } catch (e) {
          if (gen !== props.genRef.current) return;
          const msg = e instanceof Error ? e.message : String(e);
          if (msg === "cancelled") return;
          needBackoff = true;
          const result = { ...props.processedRef.current[idx], error: msg };
          props.processedRef.current = { ...props.processedRef.current, [idx]: result };
          props.setProcessed((prev) => ({ ...prev, [idx]: result }));
        } finally {
          settled = true;
          window.clearTimeout(speedTimer);
          if (!props.leavingRef.current && gen === props.genRef.current) props.onTransferChange(idx);
          inFlight.current.delete(idx);
          props.loadGovernor.release(requestId, performance.now());
          emitInflight();
          if (!props.leavingRef.current && gen === props.genRef.current) {
            if (needBackoff) {
              decreaseRampLimit();
            } else if (shouldRampUp) {
              increaseRampLimit();
            }
          }
          schedulePump();
        }
      })();
    }
  }, [
    clampRampLimit,
    decreaseRampLimit,
    emitInflight,
    increaseRampLimit,
    props.aid,
    props.foreground,
    props.cacheOnly,
    props.viewport,
    props.genRef,
    props.leavingRef,
    props.loadGovernor,
    props.maxConcurrencyRef,
    props.objectUrlsByIndex,
    props.onTransferChange,
    props.processedRef,
    props.readKeyRef,
    props.setProcessed,
    props.startPage,
    schedulePump,
  ]);

  useEffect(() => {
    pumpFnRef.current = () => {
      void pump();
    };
  }, [pump]);

  useEffect(() => {
    const owner = ownerRef.current;
    const unsubscribe = props.loadGovernor.subscribe(schedulePump);
    return () => {
      unsubscribe();
      props.loadGovernor.removeDemand(owner);
    };
  }, [props.loadGovernor, schedulePump]);

  useEffect(() => {
    schedulePump();
  }, [
    schedulePump,
    props.segmentNums,
    props.images.length,
    props.viewport,
    props.startPage,
    props.requestToken,
    props.foreground,
  ]);

  return null;
});
