import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  DEFAULT_READ_IMG_SCALE,
  getContinuousReading,
  getReadImageScale,
  getReadMaxConcurrency,
  getReadWheelMultiplier,
  MAX_READ_IMG_SCALE,
  MIN_READ_IMG_SCALE,
  setContinuousReading,
  setReadWheelMultiplier,
  subscribeSettings,
} from "../settings/userSettings";

function getLocalImageScaleKey(aid: string) {
  return `jm_read_image_scale_local_${aid}`;
}

function loadLocalImageScale(aid: string): number | null {
  if (!aid) return null;
  try {
    const raw = localStorage.getItem(getLocalImageScaleKey(aid));
    if (!raw) return null;
    const n = Number(raw);
    if (!Number.isFinite(n)) return null;
    return Math.min(MAX_READ_IMG_SCALE, Math.max(MIN_READ_IMG_SCALE, n));
  } catch {
    return null;
  }
}

function saveLocalImageScale(aid: string, v: number | null) {
  if (!aid) return;
  try {
    const key = getLocalImageScaleKey(aid);
    if (v == null) {
      localStorage.removeItem(key);
      return;
    }
    const n = Math.min(MAX_READ_IMG_SCALE, Math.max(MIN_READ_IMG_SCALE, v));
    localStorage.setItem(key, String(n));
  } catch {
    // ignore
  }
}

export function useReadSettingsState(aid: string) {
  const wheelMultiplierRef = useRef<number>(getReadWheelMultiplier());
  const maxConcurrencyRef = useRef<number>(getReadMaxConcurrency());
  const [wheelMultiplier, setWheelMultiplier] = useState(() => getReadWheelMultiplier());
  const [globalScale, setGlobalScale] = useState(() => getReadImageScale());
  const [localScale, setLocalScale] = useState<number | null>(() => loadLocalImageScale(aid));
  const [continuousReading, setContinuousReadingState] = useState(() => getContinuousReading());

  useEffect(() => {
    setLocalScale(loadLocalImageScale(aid));
  }, [aid]);

  const effectiveScale = useMemo(
    () => localScale ?? globalScale ?? DEFAULT_READ_IMG_SCALE,
    [globalScale, localScale],
  );

  const handleLocalScaleChange = useCallback(
    (v: number) => {
      setLocalScale(v);
      saveLocalImageScale(aid, v);
    },
    [aid],
  );

  const handleLocalScaleReset = useCallback(() => {
    setLocalScale(DEFAULT_READ_IMG_SCALE);
    saveLocalImageScale(aid, DEFAULT_READ_IMG_SCALE);
  }, [aid]);

  const handleLocalScaleFollow = useCallback(() => {
    setLocalScale(null);
    saveLocalImageScale(aid, null);
  }, [aid]);

  const handleWheelMultiplierChange = useCallback((v: number) => {
    setWheelMultiplier(v);
    setReadWheelMultiplier(v);
  }, []);

  const handleContinuousReadingChange = useCallback((enabled: boolean) => {
    setContinuousReadingState(enabled);
    setContinuousReading(enabled);
  }, []);

  useEffect(() => {
    wheelMultiplierRef.current = getReadWheelMultiplier();
    maxConcurrencyRef.current = getReadMaxConcurrency();
    return subscribeSettings(() => {
      wheelMultiplierRef.current = getReadWheelMultiplier();
      maxConcurrencyRef.current = getReadMaxConcurrency();
      setGlobalScale(getReadImageScale());
      setWheelMultiplier(getReadWheelMultiplier());
      setContinuousReadingState(getContinuousReading());
    });
  }, []);

  return {
    wheelMultiplierRef,
    maxConcurrencyRef,
    wheelMultiplier,
    localScale,
    effectiveScale,
    handleLocalScaleChange,
    handleLocalScaleReset,
    handleLocalScaleFollow,
    handleWheelMultiplierChange,
    continuousReading,
    handleContinuousReadingChange,
  };
}
