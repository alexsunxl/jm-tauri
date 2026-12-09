import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { openUrl } from "@tauri-apps/plugin-opener";

import type { Session } from "../auth/session";
import {
  DEFAULT_WHEEL_MULTIPLIER,
  DEFAULT_READ_IMG_SCALE,
  DEFAULT_READ_MAX_CONCURRENCY,
  getContinuousReading,
  getReadMaxConcurrency,
  getReadWheelMultiplier,
  getReadImageScale,
  MAX_READ_MAX_CONCURRENCY,
  MAX_WHEEL_MULTIPLIER,
  MAX_READ_IMG_SCALE,
  MIN_READ_MAX_CONCURRENCY,
  MIN_WHEEL_MULTIPLIER,
  MIN_READ_IMG_SCALE,
  setReadMaxConcurrency,
  setReadWheelMultiplier,
  setReadImageScale,
  setContinuousReading,
  subscribeSettings,
} from "../settings/userSettings";
import { useToast } from "../components/Toast";
import { Check, HelpCircle, Loader2, RefreshCw, Trash2 } from "lucide-react";
import { getAppearance, setAppearance } from "../settings/appearance";

const APPEARANCES = [
  { value: "system", label: "跟随系统" },
  { value: "light", label: "浅色" },
  { value: "dark", label: "深色" },
] as const;

type UpdateAssetInfo = {
  name: string;
  url: string;
  size: number;
};

type UpdateCheckInfo = {
  currentVersion: string;
  currentTag?: string | null;
  latestTag?: string | null;
  releaseUrl?: string | null;
  notes?: string | null;
  hasUpdate: boolean;
  asset?: UpdateAssetInfo | null;
  isDev: boolean;
  compareMode?: string | null;
};

type UpdateDownloadInfo = {
  path: string;
  name: string;
};

type UpdateDownloadProgressEvent = {
  url: string;
  downloadedBytes: number;
  totalBytes?: number | null;
  percent?: number | null;
};

type ApiLatencyCell = {
  text: string;
  ok: boolean;
};

type ReadCacheComicStats = {
  aid: string;
  files: number;
  bytes: number;
  updatedAt: number;
  newestMs?: number;
};

const UPDATE_DOWNLOAD_PROGRESS_EVENT = "app-update-download-progress";

function buildChannelFromVersion(version: string) {
  const trimmed = version.trim();
  const plusIdx = trimmed.indexOf("+");
  if (plusIdx < 0) return "dev";
  const tag = trimmed.slice(plusIdx + 1).trim();
  if (!tag) return "dev";
  return tag.startsWith("jm-") ? "release" : "dev";
}

export default function SettingsPage(props: { session: Session; onLogout: () => void }) {
  const { showToast } = useToast();
  const [appearance, setAppearanceState] = useState(getAppearance);
  const [wheelMultiplier, setWheelMultiplier] = useState(() => getReadWheelMultiplier());
  const [imageScale, setImageScale] = useState(() => getReadImageScale());
  const [readConcurrency, setReadConcurrency] = useState(() => getReadMaxConcurrency());
  const [continuousReading, setContinuousReadingState] = useState(() => getContinuousReading());
  const [socksProxy, setSocksProxy] = useState("");
  const [proxyLoading, setProxyLoading] = useState(false);
  const [proxyMsg, setProxyMsg] = useState<{ ok: boolean; text: string } | null>(null);
  const [apiBase, setApiBase] = useState("");
  const [apiBaseList, setApiBaseList] = useState<string[]>([]);
  const [apiLatency, setApiLatency] = useState<Record<string, ApiLatencyCell>>({});
  const [apiLatencyLoading, setApiLatencyLoading] = useState(false);
  const [apiDomainRefreshing, setApiDomainRefreshing] = useState(false);
  const [apiBaseSwitching, setApiBaseSwitching] = useState<string | null>(null);
  const [cacheStats, setCacheStats] = useState<{
    totalBytes: number;
    totalFiles: number;
    totalComics: number;
    updatedAt: number;
    elapsedMs?: number;
  } | null>(null);
  const [appVersion, setAppVersion] = useState<string>("");
  const buildChannel = useMemo(() => buildChannelFromVersion(appVersion), [appVersion]);
  const isDevBuild = buildChannel !== "release";
  const [updateInfo, setUpdateInfo] = useState<UpdateCheckInfo | null>(null);
  const [updateError, setUpdateError] = useState("");
  const [updateLoading, setUpdateLoading] = useState(false);
  const [updateDownloading, setUpdateDownloading] = useState(false);
  const [updateDownloadProgress, setUpdateDownloadProgress] = useState<number | null>(null);
  const [cacheError, setCacheError] = useState("");
  const [cacheRefreshing, setCacheRefreshing] = useState(false);
  const [cacheCleaning, setCacheCleaning] = useState(false);
  const [cacheDetailOpen, setCacheDetailOpen] = useState(false);
  const [cacheItems, setCacheItems] = useState<ReadCacheComicStats[]>([]);
  const [cacheItemDeleting, setCacheItemDeleting] = useState<Record<string, boolean>>({});
  const [cacheTipOpen, setCacheTipOpen] = useState(false);
  const cacheTipRef = useRef<HTMLDivElement | null>(null);
  const updateDownloadUrlRef = useRef("");

  const formatBytes = (bytes: number) => {
    if (!Number.isFinite(bytes)) return "0 B";
    const units = ["B", "KB", "MB", "GB", "TB"];
    let v = Math.max(0, bytes);
    let idx = 0;
    while (v >= 1024 && idx < units.length - 1) {
      v /= 1024;
      idx += 1;
    }
    return `${v.toFixed(idx === 0 ? 0 : 1)} ${units[idx]}`;
  };

  useEffect(() => {
    return subscribeSettings(() => {
      setWheelMultiplier(getReadWheelMultiplier());
      setImageScale(getReadImageScale());
      setReadConcurrency(getReadMaxConcurrency());
      setContinuousReadingState(getContinuousReading());
    });
  }, []);

  const refreshApiDomainList = useCallback(async () => {
    setApiDomainRefreshing(true);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const list = await invoke<string[]>("api_api_domain_fetch");
      const current = await invoke<string>("api_api_base_current");
      setApiBase(current);
      setApiBaseList(Array.isArray(list) ? list : []);
      setApiLatency((prev) => {
        const next: Record<string, ApiLatencyCell> = {};
        for (const base of Array.isArray(list) ? list : []) {
          const v = prev[base];
          if (v) next[base] = v;
        }
        return next;
      });
      showToast({ ok: true, text: `已更新域名列表（${Array.isArray(list) ? list.length : 0}）` });
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      showToast({ ok: false, text: `更新失败：${msg}` });
    } finally {
      setApiDomainRefreshing(false);
    }
  }, [showToast]);

  const speedTestApiDomainList = useCallback(async () => {
    if (!apiBaseList.length) return;
    setApiLatencyLoading(true);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const result = await invoke<Array<{ base: string; ms: number; ok: boolean; status?: number | null }>>(
        "api_api_base_latency",
      );
      const next: Record<string, ApiLatencyCell> = {};
      for (const item of result ?? []) {
        if (!item?.base) continue;
        if (item.ok) {
          next[item.base] = { text: `${item.ms}ms`, ok: true };
        } else if (item.status) {
          next[item.base] = { text: `HTTP ${item.status}`, ok: false };
        } else {
          next[item.base] = { text: "失败", ok: false };
        }
      }
      setApiLatency(next);
    } catch {
      setApiLatency({});
    } finally {
      setApiLatencyLoading(false);
    }
  }, [apiBaseList.length]);

  const selectApiBase = useCallback(
    async (base: string) => {
      if (!base || base === apiBase) return;
      setApiBaseSwitching(base);
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        const selected = await invoke<string>("api_api_base_select", { base });
        setApiBase(selected);
        showToast({ ok: true, text: `已切换 API 域名：${selected}` });
      } catch (e) {
        const msg = e instanceof Error ? e.message : String(e);
        showToast({ ok: false, text: `切换失败：${msg}` });
      } finally {
        setApiBaseSwitching(null);
      }
    },
    [apiBase, showToast],
  );

  useEffect(() => {
    let cancelled = false;
    const run = async () => {
      try {
        setProxyLoading(true);
        const { invoke } = await import("@tauri-apps/api/core");
        const cfg = await invoke<{ socksProxy?: string | null }>("api_config_get");
        if (cancelled) return;
        setSocksProxy(typeof cfg?.socksProxy === "string" ? cfg.socksProxy : "");
      } catch (e) {
        if (cancelled) return;
        const msg = e instanceof Error ? e.message : String(e);
        setProxyMsg({ ok: false, text: `读取代理配置失败：${msg}` });
      } finally {
        if (!cancelled) setProxyLoading(false);
      }
    };
    void run();
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    let cancelled = false;
    const run = async () => {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        const current = await invoke<string>("api_api_base_current");
        const list = await invoke<string[]>("api_api_base_list");
        if (cancelled) return;
        setApiBase(current);
        setApiBaseList(Array.isArray(list) ? list : []);
      } catch {
        if (!cancelled) {
          setApiBase("");
          setApiBaseList([]);
        }
      }
    };
    void run();
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    let cancelled = false;
    const run = async () => {
      try {
        const { getVersion } = await import("@tauri-apps/api/app");
        const v = await getVersion();
        if (!cancelled) setAppVersion(v);
      } catch {
        if (!cancelled) setAppVersion("");
      }
    };
    void run();
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    if (!cacheTipOpen) return;
    const onDown = (ev: MouseEvent) => {
      const target = ev.target as HTMLElement | null;
      if (!target) return;
      if (cacheTipRef.current?.contains(target)) return;
      setCacheTipOpen(false);
    };
    window.addEventListener("mousedown", onDown);
    return () => window.removeEventListener("mousedown", onDown);
  }, [cacheTipOpen]);

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    const setup = async () => {
      try {
        const { listen } = await import("@tauri-apps/api/event");
        const off = await listen<UpdateDownloadProgressEvent>(
          UPDATE_DOWNLOAD_PROGRESS_EVENT,
          (event) => {
            const payload = event.payload;
            if (!payload) return;
            if (updateDownloadUrlRef.current && payload.url !== updateDownloadUrlRef.current) return;
            if (typeof payload.percent === "number") {
              const pct = Math.max(0, Math.min(100, Math.round(payload.percent)));
              setUpdateDownloadProgress(pct);
              return;
            }
            if (
              typeof payload.totalBytes === "number" &&
              payload.totalBytes > 0 &&
              typeof payload.downloadedBytes === "number"
            ) {
              const pct = Math.max(
                0,
                Math.min(100, Math.round((payload.downloadedBytes / payload.totalBytes) * 100)),
              );
              setUpdateDownloadProgress(pct);
            }
          },
        );
        if (cancelled) {
          off();
          return;
        }
        unlisten = off;
      } catch {
        // ignore event registration failure
      }
    };
    void setup();
    return () => {
      cancelled = true;
      if (unlisten) unlisten();
    };
  }, []);

  useEffect(() => {
    let cancelled = false;
    const run = async () => {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        const stats = await invoke<{
          totalBytes: number;
          totalFiles: number;
          totalComics: number;
          updatedAt: number;
        }>("api_read_cache_stats");
        const items = await invoke<ReadCacheComicStats[]>("api_read_cache_list");
        if (cancelled) return;
        setCacheStats(stats);
        setCacheItems(Array.isArray(items) ? items : []);
        setCacheError("");
      } catch (e) {
        if (cancelled) return;
        const msg = e instanceof Error ? e.message : String(e);
        setCacheError(msg);
      }
    };
    void run();
    return () => {
      cancelled = true;
    };
  }, []);

  const refreshCacheStats = async () => {
    setCacheRefreshing(true);
    setCacheError("");
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("api_read_cache_refresh");
      const stats = await invoke<{
        totalBytes: number;
        totalFiles: number;
        totalComics: number;
        updatedAt: number;
        elapsedMs?: number;
      }>("api_read_cache_stats");
      const items = await invoke<ReadCacheComicStats[]>("api_read_cache_list");
      setCacheStats(stats);
      setCacheItems(Array.isArray(items) ? items : []);
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      setCacheError(msg);
    } finally {
      setCacheRefreshing(false);
    }
  };

  const cleanupCache = async () => {
    setCacheCleaning(true);
    setCacheError("");
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const stats = await invoke<{
        totalBytes: number;
        totalFiles: number;
        totalComics: number;
        updatedAt: number;
        elapsedMs?: number;
      }>("api_read_cache_cleanup", { maxBytes: 2 * 1024 * 1024 * 1024 });
      const items = await invoke<ReadCacheComicStats[]>("api_read_cache_list");
      setCacheStats(stats);
      setCacheItems(Array.isArray(items) ? items : []);
      showToast({ ok: true, text: "清理完成" });
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      setCacheError(msg);
      showToast({ ok: false, text: `清理失败：${msg}` });
    } finally {
      setCacheCleaning(false);
    }
  };

  const removeCacheItem = async (aid: string) => {
    if (!aid) return;
    setCacheItemDeleting((prev) => ({ ...prev, [aid]: true }));
    setCacheError("");
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const stats = await invoke<{
        totalBytes: number;
        totalFiles: number;
        totalComics: number;
        updatedAt: number;
        elapsedMs?: number;
      }>("api_read_cache_remove", { aid });
      const items = await invoke<ReadCacheComicStats[]>("api_read_cache_list");
      setCacheStats(stats);
      setCacheItems(Array.isArray(items) ? items : []);
      showToast({ ok: true, text: `已删除 AID ${aid} 的阅读缓存` });
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      setCacheError(msg);
      showToast({ ok: false, text: `删除失败：${msg}` });
    } finally {
      setCacheItemDeleting((prev) => ({ ...prev, [aid]: false }));
    }
  };

  const checkUpdate = useCallback(async () => {
    setUpdateLoading(true);
    setUpdateError("");
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const info = await invoke<UpdateCheckInfo>("app_update_check");
      setUpdateInfo(info);
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      setUpdateError(msg);
    } finally {
      setUpdateLoading(false);
    }
  }, []);

  const downloadUpdate = useCallback(async () => {
    if (!updateInfo?.asset?.url) {
      showToast({ ok: false, text: "暂无可用更新包" });
      return;
    }
    updateDownloadUrlRef.current = updateInfo.asset.url;
    setUpdateDownloadProgress(0);
    setUpdateDownloading(true);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const res = await invoke<UpdateDownloadInfo>("app_update_download", {
        url: updateInfo.asset.url,
        name: updateInfo.asset.name,
      });
      setUpdateDownloadProgress(100);
      showToast({ ok: true, text: `已下载：${res.path}` });
      await invoke("app_update_open", { path: res.path });
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      showToast({ ok: false, text: `更新失败：${msg}` });
      setUpdateDownloadProgress(null);
    } finally {
      setUpdateDownloading(false);
      updateDownloadUrlRef.current = "";
    }
  }, [showToast, updateInfo?.asset?.name, updateInfo?.asset?.url]);

  useEffect(() => {
    if (!appVersion) return;
    if (isDevBuild) return;
    void checkUpdate();
  }, [appVersion, checkUpdate, isDevBuild]);

  return (
    <div className="flex flex-col gap-3">
      <div className="rounded-lg border border-line bg-panel p-3 text-sm text-ink-muted shadow-sm">
        设置
      </div>

      <div className="rounded-lg border border-line bg-panel p-4 shadow-sm">
        <fieldset>
          <legend className="mb-3 text-sm font-medium text-ink">外观</legend>
          <div className="flex flex-wrap gap-2">
            {APPEARANCES.map(({ value, label }) => (
              <label key={value} className="flex cursor-pointer items-center gap-2 rounded-md border border-line px-3 py-2 text-sm text-ink">
                <input
                  type="radio"
                  name="appearance"
                  value={value}
                  checked={appearance === value}
                  onChange={() => {
                    setAppearanceState(value);
                    setAppearance(value);
                  }}
                  className="accent-control"
                />
                {label}
              </label>
            ))}
          </div>
        </fieldset>
      </div>

      <div className="rounded-lg border border-line bg-panel p-4 shadow-sm">
        <div className="mb-3 text-sm font-medium text-ink">账号</div>
        <div className="mb-3 space-y-1 text-sm text-ink-secondary">
          <div>用户名：{props.session.user.username}</div>
          <div>UID：{String(props.session.user.uid)}</div>
          <div>
            等级：LV{props.session.user.level}
            {props.session.user.level_name ? ` · ${props.session.user.level_name}` : ""}
          </div>
          <div>金币：{props.session.user.coin}</div>
        </div>
        <button
          type="button"
          className="h-9 rounded-md border border-line bg-panel px-3 text-sm font-medium text-ink hover:bg-subtle"
          onClick={props.onLogout}
        >
          退出登录
        </button>
      </div>

      <div className="rounded-lg border border-line bg-panel p-4 shadow-sm">
        <div className="mb-3 text-sm font-medium text-ink">缓存状态</div>
        <div className="mb-2 flex items-center gap-2">
          <button
            type="button"
            className="h-8 rounded-md border border-line bg-panel px-2 text-sm hover:bg-subtle disabled:opacity-60"
            onClick={() => void refreshCacheStats()}
            disabled={cacheRefreshing || cacheCleaning}
          >
            手动刷新
          </button>
          <button
            type="button"
            className="h-8 rounded-md border border-line bg-panel px-2 text-sm hover:bg-subtle disabled:opacity-60"
            onClick={() => setCacheDetailOpen((v) => !v)}
            disabled={cacheRefreshing || cacheCleaning}
          >
            {cacheDetailOpen ? "收起详情" : "缓存详情"}
          </button>
          <div className="relative flex items-center gap-1" ref={cacheTipRef}>
            <button
              type="button"
              className="h-8 rounded-md border border-line bg-panel px-2 text-sm text-danger hover:bg-subtle disabled:opacity-60"
              onClick={() => void cleanupCache()}
              disabled={cacheRefreshing || cacheCleaning}
            >
              清除缓存
            </button>
            <button
              type="button"
              className="flex h-8 w-8 items-center justify-center rounded-md text-ink-muted hover:bg-subtle"
              onClick={() => setCacheTipOpen((v) => !v)}
              aria-label="查看缓存清理策略"
            >
              <HelpCircle className="h-4 w-4" />
            </button>
            {cacheTipOpen ? (
              <div className="absolute left-1/2 top-9 z-10 w-[min(320px,90vw)] -translate-x-1/2 rounded-md border border-line bg-panel p-2 text-xs text-ink-secondary shadow-md break-words md:left-auto md:right-0 md:translate-x-0 md:w-64">
                超过 2GB 时，从最久未访问的漫画开始清理；每次清理仅删除阅读缓存目录下的内容。
              </div>
            ) : null}
          </div>
          {cacheRefreshing ? <div className="text-xs text-ink-subtle">正在计算...</div> : null}
          {cacheCleaning ? <div className="text-xs text-ink-subtle">正在清理...</div> : null}
        </div>
        {cacheError ? (
          <div className="text-sm text-danger">读取失败：{cacheError}</div>
        ) : cacheStats ? (
          <div className="space-y-1 text-sm text-ink-secondary">
            <div>阅读缓存：{formatBytes(cacheStats.totalBytes)}</div>
            <div>
              文件数：{cacheStats.totalFiles} · 漫画数：{cacheStats.totalComics}
            </div>
            <div>计算耗时：{cacheStats.elapsedMs ? `${cacheStats.elapsedMs} ms` : "—"}</div>
            <div className="text-xs text-ink-subtle">
              更新于：{cacheStats.updatedAt ? new Date(cacheStats.updatedAt).toLocaleString() : "—"}
            </div>
          </div>
        ) : (
          <div className="text-sm text-ink-subtle">加载中…</div>
        )}
        {cacheDetailOpen ? (
          <div className="mt-3 overflow-hidden rounded-md border border-line">
            {cacheItems.length === 0 ? (
              <div className="p-3 text-sm text-ink-subtle">暂无阅读缓存条目</div>
            ) : (
              <div className="max-h-80 overflow-auto divide-y divide-line-soft">
                {cacheItems.map((item) => (
                  <div key={item.aid} className="flex items-center gap-3 px-3 py-2 text-sm">
                    <div className="min-w-0 flex-1">
                      <div className="truncate font-medium text-ink">AID：{item.aid}</div>
                      <div className="truncate text-xs text-ink-subtle">
                        {formatBytes(item.bytes)} · {item.files} 个文件
                        {item.newestMs ? ` · 最近 ${new Date(item.newestMs).toLocaleString()}` : ""}
                      </div>
                    </div>
                    <button
                      type="button"
                      className="inline-flex h-8 items-center gap-1 rounded-md border border-line bg-panel px-2 text-xs text-danger hover:bg-subtle disabled:opacity-60"
                      onClick={() => void removeCacheItem(item.aid)}
                      disabled={Boolean(cacheItemDeleting[item.aid]) || cacheRefreshing || cacheCleaning}
                    >
                      {cacheItemDeleting[item.aid] ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <Trash2 className="h-3.5 w-3.5" />
                      )}
                      删除
                    </button>
                  </div>
                ))}
              </div>
            )}
          </div>
        ) : null}
      </div>

      <div className="hidden md:block rounded-lg border border-line bg-panel p-4 shadow-sm">
        <div className="mb-3 text-sm font-medium text-ink">阅读滚动</div>

        <div className="space-y-3">
          <label className="flex cursor-pointer items-center justify-between gap-3 rounded-md border border-line px-3 py-2">
            <span className="min-w-0">
              <span className="block text-sm font-medium text-ink">连续阅读</span>
              <span className="block text-xs text-ink-subtle">预加载相邻章节，可跨章节来回滚动</span>
            </span>
            <input
              type="checkbox"
              checked={continuousReading}
              onChange={(event) => {
                const enabled = event.currentTarget.checked;
                setContinuousReadingState(enabled);
                setContinuousReading(enabled);
              }}
              className="h-4 w-4 flex-none accent-control"
            />
          </label>

          <div className="text-sm text-ink-secondary">
            鼠标滚轮滚动倍率：<span className="font-medium text-ink">{wheelMultiplier.toFixed(1)}x</span>
          </div>
          <input
            type="range"
            min={MIN_WHEEL_MULTIPLIER}
            max={MAX_WHEEL_MULTIPLIER}
            step={0.1}
            value={wheelMultiplier}
            onChange={(e) => {
              const v = Number(e.currentTarget.value);
              setWheelMultiplier(v);
              setReadWheelMultiplier(v);
            }}
            className="w-full"
          />
          <div className="flex items-center justify-between text-xs text-ink-subtle">
            <div>{MIN_WHEEL_MULTIPLIER.toFixed(1)}x</div>
            <div>{MAX_WHEEL_MULTIPLIER.toFixed(1)}x</div>
          </div>
          <div className="text-xs text-ink-subtle">
            仅对“鼠标滚轮”增幅，触控板/平滑滚动不受影响。
          </div>
          <button
            type="button"
            className="h-9 rounded-md border border-line bg-panel px-3 text-sm hover:bg-subtle"
            onClick={() => {
              setWheelMultiplier(DEFAULT_WHEEL_MULTIPLIER);
              setReadWheelMultiplier(DEFAULT_WHEEL_MULTIPLIER);
            }}
          >
            恢复默认（{DEFAULT_WHEEL_MULTIPLIER.toFixed(1)}x）
          </button>

          <div className="pt-3 text-sm text-ink-secondary">
            阅读图片大小：<span className="font-medium text-ink">{Math.round(imageScale * 100)}%</span>
          </div>
          <input
            type="range"
            min={Math.round(MIN_READ_IMG_SCALE * 100)}
            max={Math.round(MAX_READ_IMG_SCALE * 100)}
            step={5}
            value={Math.round(imageScale * 100)}
            onChange={(e) => {
              const v = Number(e.currentTarget.value) / 100;
              setImageScale(v);
              setReadImageScale(v);
            }}
            className="w-full"
          />
          <div className="flex items-center justify-between text-xs text-ink-subtle">
            <div>{Math.round(MIN_READ_IMG_SCALE * 100)}%</div>
            <div>{Math.round(MAX_READ_IMG_SCALE * 100)}%</div>
          </div>
          <button
            type="button"
            className="h-9 rounded-md border border-line bg-panel px-3 text-sm hover:bg-subtle"
            onClick={() => {
              setImageScale(DEFAULT_READ_IMG_SCALE);
              setReadImageScale(DEFAULT_READ_IMG_SCALE);
            }}
          >
            恢复默认（{Math.round(DEFAULT_READ_IMG_SCALE * 100)}%）
          </button>

        </div>
      </div>

      <div className="rounded-lg border border-line bg-panel p-4 shadow-sm">
        <div className="mb-3 text-sm font-medium text-ink">阅读性能</div>
        <div className="space-y-3">
          <div className="text-sm text-ink-secondary">
            图片处理并发数：<span className="font-medium text-ink">{readConcurrency}</span>
          </div>
          <input
            type="range"
            min={MIN_READ_MAX_CONCURRENCY}
            max={MAX_READ_MAX_CONCURRENCY}
            step={1}
            value={readConcurrency}
            onChange={(e) => {
              const v = Number(e.currentTarget.value);
              setReadConcurrency(v);
              setReadMaxConcurrency(v);
            }}
            className="w-full"
          />
          <div className="flex items-center justify-between text-xs text-ink-subtle">
            <div>{MIN_READ_MAX_CONCURRENCY}</div>
            <div>{MAX_READ_MAX_CONCURRENCY}</div>
          </div>
          <div className="text-xs text-ink-subtle">
            调度采用慢启动爬升（先用较低并发快速出首屏的图片，确认稳定后再逐步增加到并发上限）：优先保证可视区内容，再尽量吃满带宽。
          </div>
          <button
            type="button"
            className="h-9 rounded-md border border-line bg-panel px-3 text-sm hover:bg-subtle"
            onClick={() => {
              setReadConcurrency(DEFAULT_READ_MAX_CONCURRENCY);
              setReadMaxConcurrency(DEFAULT_READ_MAX_CONCURRENCY);
            }}
          >
            恢复默认（{DEFAULT_READ_MAX_CONCURRENCY}）
          </button>
        </div>
      </div>

      <div className="rounded-lg border border-line bg-panel p-4 shadow-sm">
        <div className="mb-3 text-sm font-medium text-ink">网络代理</div>
        <div className="space-y-3">
          <div className="text-xs text-ink-subtle">
            SOCKS 代理（示例：<span className="font-mono">socks5://127.0.0.1:1080</span>），留空表示不使用代理。
          </div>
          <input
            className="h-9 w-full rounded-md border border-line bg-panel px-3 text-sm"
            placeholder="socks5://127.0.0.1:1080"
            value={socksProxy}
            onChange={(e) => setSocksProxy(e.currentTarget.value)}
          />
          <div className="flex items-center gap-2">
            <button
              type="button"
              className="h-9 rounded-md border border-line bg-panel px-3 text-sm hover:bg-subtle disabled:opacity-60"
              disabled={proxyLoading}
              onClick={() => {
                void (async () => {
                  try {
                    setProxyLoading(true);
                    setProxyMsg(null);
                    const { invoke } = await import("@tauri-apps/api/core");
                    const v = socksProxy.trim();
                    await invoke("api_config_set_socks_proxy", { proxy: v ? v : null });
                    setProxyMsg({ ok: true, text: "已保存（下次请求生效）" });
                    window.setTimeout(() => setProxyMsg(null), 1500);
                  } catch (e) {
                    const msg = e instanceof Error ? e.message : String(e);
                    setProxyMsg({ ok: false, text: `保存失败：${msg}` });
                    window.setTimeout(() => setProxyMsg(null), 2500);
                  } finally {
                    setProxyLoading(false);
                  }
                })();
              }}
            >
              保存
            </button>
            <button
              type="button"
              className="h-9 rounded-md border border-line bg-panel px-3 text-sm hover:bg-subtle disabled:opacity-60"
              disabled={proxyLoading}
              onClick={() => setSocksProxy("")}
            >
              清空
            </button>
          </div>
          {proxyMsg ? (
            <div
              className={`rounded-md border bg-panel p-2 text-sm ${
                proxyMsg.ok ? "border-success-line text-success" : "border-danger-line text-danger"
              }`}
            >
              {proxyMsg.text}
            </div>
          ) : null}
        </div>
      </div>

      <div className="rounded-lg border border-line bg-panel p-4 shadow-sm">
        <div className="mb-3 flex items-center justify-between gap-2">
          <div className="text-sm font-medium text-ink">API 域名</div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              className="h-8 rounded-md border border-line bg-panel px-2 text-xs text-ink-secondary hover:bg-subtle disabled:opacity-60"
              disabled={apiDomainRefreshing}
              onClick={() => void refreshApiDomainList()}
            >
              {apiDomainRefreshing ? (
                <span className="flex items-center gap-1">
                  <Loader2 className="h-3 w-3 animate-spin" />
                  更新中...
                </span>
              ) : (
                <span className="flex items-center gap-1">
                  <RefreshCw className="h-3 w-3" />
                  更新列表
                </span>
              )}
            </button>
            <button
              type="button"
              className="h-8 rounded-md border border-line bg-panel px-2 text-xs text-ink-secondary hover:bg-subtle disabled:opacity-60"
              disabled={apiLatencyLoading || apiDomainRefreshing || apiBaseList.length === 0}
              onClick={() => void speedTestApiDomainList()}
            >
              {apiLatencyLoading ? (
                <span className="flex items-center gap-1">
                  <Loader2 className="h-3 w-3 animate-spin" />
                  测速中...
                </span>
              ) : (
                "测速"
              )}
            </button>
          </div>
        </div>

        <div className="grid grid-cols-[1fr_90px] items-center gap-x-4 gap-y-2 text-xs">
          <div className="text-ink-muted">域名</div>
          <div className="text-center text-ink-muted">上次测速</div>
          {apiBaseList.length ? (
            apiBaseList.map((base) => {
              const active = apiBase && base === apiBase;
              const latency = apiLatency[base];
              const switching = apiBaseSwitching === base;
              return (
                <div key={base} className="contents">
                  <button
                    type="button"
                    disabled={active || apiDomainRefreshing || apiBaseSwitching != null}
                    onClick={() => void selectApiBase(base)}
                    className={`flex w-full min-w-0 items-center gap-2 rounded-md px-2 py-1 text-left hover:bg-subtle disabled:opacity-60 ${
                      active ? "text-success" : "text-ink-secondary"
                    }`}
                    title={base}
                  >
                    {active ? (
                      <Check className="h-3 w-3 shrink-0" />
                    ) : (
                      <span className="h-3 w-3 shrink-0 rounded-full border border-line-strong" />
                    )}
                    <span className="min-w-0 flex-1 truncate">{base}</span>
                    {switching ? <Loader2 className="h-3 w-3 shrink-0 animate-spin" /> : null}
                    {active ? <span className="shrink-0 text-[10px]">当前</span> : null}
                  </button>
                  <div
                    className={`text-center ${
                      latency ? (latency.ok ? "text-ink-muted" : "text-danger") : "text-ink-faint"
                    }`}
                    title={latency?.text ?? ""}
                  >
                    {latency?.text ?? "—"}
                  </div>
                </div>
              );
            })
          ) : (
            <div className="col-span-2 text-center text-xs text-ink-subtle">暂无可用域名</div>
          )}
        </div>

        <div className="mt-2 text-xs text-ink-subtle">选择后作为优先域名；请求失败时仍会自动切换。</div>
      </div>

      <div className="rounded-lg border border-line bg-panel p-4 shadow-sm">
        <div className="mb-3 text-sm font-medium text-ink">阅读进度数据库</div>
        <div className="space-y-2 text-xs text-ink-muted">
          <div>导出/导入的是 read-progress.sled 目录的压缩包。</div>
          <div>导入后建议重启应用生效。</div>
        </div>
        <div className="mt-3 flex items-center gap-2">
          <button
            type="button"
            className="h-9 rounded-md border border-line bg-panel px-3 text-sm hover:bg-subtle"
            onClick={() => {
              void (async () => {
                try {
                  const { invoke } = await import("@tauri-apps/api/core");
                  const res = await invoke<{ path: string }>("api_read_progress_export", {
                    path: null,
                  });
                  showToast({ ok: true, text: `已导出：${res.path}` });
                } catch (e) {
                  const msg = e instanceof Error ? e.message : String(e);
                  showToast({ ok: false, text: `导出失败：${msg}` });
                }
              })();
            }}
          >
            导出
          </button>
          <button
            type="button"
            className="h-9 rounded-md border border-line bg-panel px-3 text-sm hover:bg-subtle"
            onClick={() => {
              void (async () => {
                try {
                  const { invoke } = await import("@tauri-apps/api/core");
                  const path = window.prompt("导入路径（zip 包）");
                  if (!path || !path.trim()) {
                    showToast({ ok: false, text: "导入路径不能为空" });
                    return;
                  }
                  await invoke("api_read_progress_import", {
                    path: path.trim(),
                  });
                  showToast({ ok: true, text: "已导入，请重启应用生效" });
                } catch (e) {
                  const msg = e instanceof Error ? e.message : String(e);
                  showToast({ ok: false, text: `导入失败：${msg}` });
                }
              })();
            }}
          >
            导入
          </button>
        </div>
      </div>

      {appVersion ? (
        <div className="rounded-lg border border-line bg-panel p-4 shadow-sm">
          <div className="mb-3 text-sm font-medium text-ink">关于</div>
          <div className="text-sm text-ink-secondary">
            版本：{appVersion}（{isDevBuild ? "dev" : "release"}）
          </div>
          {updateInfo?.currentTag ? (
            <div className="mt-1 text-xs text-ink-subtle">构建：{updateInfo.currentTag}</div>
          ) : null}

          {isDevBuild ? (
            <div className="mt-2 text-xs text-ink-subtle">开发模式不检查更新</div>
          ) : (
            <div className="mt-3 rounded-md border border-line bg-subtle p-3 text-xs text-ink-muted">
              <div>最新版本：{updateInfo?.latestTag ?? "—"}</div>
              <div>
                状态：
                {updateInfo
                  ? updateInfo.hasUpdate
                    ? "发现新版本"
                    : "已是最新"
                  : "—"}
              </div>
              <div>
                更新包：
                {updateInfo
                  ? updateInfo.asset
                    ? `${updateInfo.asset.name}（${formatBytes(updateInfo.asset.size)}）`
                    : "当前平台暂无自动更新包"
                  : "—"}
              </div>
              {updateLoading ? <div className="mt-1 text-xs text-ink-subtle">正在检查...</div> : null}
              {updateDownloading ? (
                <div className="mt-1 text-xs text-ink-subtle">
                  正在下载...
                  {typeof updateDownloadProgress === "number" ? ` ${updateDownloadProgress}%` : ""}
                </div>
              ) : null}
              {updateDownloading && typeof updateDownloadProgress === "number" ? (
                <div className="mt-1 h-1.5 w-full overflow-hidden rounded bg-pressed">
                  <div
                    className="h-full rounded bg-emerald-500 transition-all"
                    style={{ width: `${Math.max(0, Math.min(100, updateDownloadProgress))}%` }}
                  />
                </div>
              ) : null}
              {updateError ? (
                <div className="mt-1 text-xs text-danger">检查失败：{updateError}</div>
              ) : null}
              <div className="mt-2 flex flex-wrap items-center gap-2">
                <button
                  type="button"
                  className="h-8 rounded-md border border-line bg-panel px-2 text-xs text-ink hover:bg-subtle disabled:opacity-60"
                  onClick={() => void checkUpdate()}
                  disabled={updateLoading}
                >
                  检查更新
                </button>
                {updateInfo?.hasUpdate && updateInfo.asset ? (
                  <button
                    type="button"
                    className="h-8 rounded-md border border-line bg-panel px-2 text-xs text-ink hover:bg-subtle disabled:opacity-60"
                    onClick={() => void downloadUpdate()}
                    disabled={updateDownloading}
                  >
                    自动更新
                  </button>
                ) : null}
                <button
                  type="button"
                  className="h-8 rounded-md border border-line bg-panel px-2 text-xs text-ink hover:bg-subtle"
                  onClick={() =>
                    openUrl(updateInfo?.releaseUrl || "https://github.com/alexsunxl/jm-tauri/releases/latest")
                  }
                >
                  打开发布页
                </button>
              </div>
            </div>
          )}
        </div>
      ) : null}
    </div>
  );
}
