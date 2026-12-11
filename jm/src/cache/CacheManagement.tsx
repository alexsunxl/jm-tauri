import { useEffect, useRef, useState } from "react";
import { HardDrive, RefreshCw, Trash2 } from "lucide-react";
import { useToast } from "../components/Toast";
import { formatBytes } from "../format/bytes";
import CacheDownloadPanel from "./CacheDownloadPanel";
import { useCacheDownloads } from "./CacheDownloads";

type CacheItem = {
  aid: string;
  title?: string | null;
  files: number;
  bytes: number;
};

type CacheOverview = {
  totalBytes: number;
  totalFiles: number;
  totalComics: number;
  items: CacheItem[];
};

const CACHE_LIMIT = 2 * 1024 * 1024 * 1024;
const ACTION_CLASS = "inline-flex min-h-9 items-center justify-center gap-1.5 whitespace-nowrap rounded-md border border-line px-2.5 text-xs font-medium hover:bg-subtle disabled:opacity-60";

export default function CacheManagement() {
  const { active, job } = useCacheDownloads();
  const { showToast } = useToast();
  const [overview, setOverview] = useState<CacheOverview | null>(null);
  const [pending, setPending] = useState<string | null>(null);
  const [error, setError] = useState("");
  const request = useRef(0);

  async function load(command: "api_read_cache_overview" | "api_read_cache_cleanup" | "api_read_cache_remove", aid?: string) {
    const id = ++request.current;
    setPending(command === "api_read_cache_remove" ? aid ?? null : command);
    setError("");
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const args = command === "api_read_cache_cleanup" ? { maxBytes: CACHE_LIMIT } : aid ? { aid } : undefined;
      const next = await invoke<CacheOverview>(command, args);
      if (request.current !== id) return;
      setOverview(next);
      if (command !== "api_read_cache_overview") {
        showToast({ ok: true, text: command === "api_read_cache_remove" ? "已删除阅读缓存" : "缓存清理完成" });
      }
    } catch (failure) {
      if (request.current === id) setError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      if (request.current === id) setPending(null);
    }
  }

  useEffect(() => {
    void load("api_read_cache_overview");
    return () => { ++request.current; };
    // Refresh the inventory when the transfer starts or finishes, not on every image.
  }, [active]);

  const bytes = overview?.totalBytes ?? 0;
  const usage = Math.min(100, Math.round((bytes * 100) / CACHE_LIMIT));
  return (
    <>
      {job && <CacheDownloadPanel job={job} showTitle />}
      <section aria-label="缓存管理" className="min-w-0 space-y-3 rounded-lg border border-line bg-panel p-3 shadow-sm sm:p-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="flex items-center gap-2 text-sm font-semibold text-ink">
            <HardDrive className="h-4 w-4 shrink-0" aria-hidden="true" />
            缓存管理
          </h2>
          <div className="flex flex-wrap gap-2">
            <button type="button" className={ACTION_CLASS} disabled={pending !== null} onClick={() => void load("api_read_cache_overview")}>
              <RefreshCw className={`h-3.5 w-3.5 ${pending === "api_read_cache_overview" ? "motion-safe:animate-spin" : ""}`} aria-hidden="true" />
              刷新
            </button>
            <button
              type="button"
              className={`${ACTION_CLASS} text-danger`}
              disabled={active || pending !== null || bytes <= CACHE_LIMIT}
              onClick={() => void load("api_read_cache_cleanup")}
            >
              清理超额
            </button>
          </div>
        </div>
        {error && <p role="alert" className="break-words text-xs text-danger">{error}</p>}
        {overview ? (
          <>
            <div className="space-y-1.5">
              <div className="flex flex-wrap items-baseline justify-between gap-1 text-xs text-ink-muted">
                <p><strong className="text-base tabular-nums text-ink">{formatBytes(bytes)}</strong> / {formatBytes(CACHE_LIMIT)}</p>
                <p className="tabular-nums">{overview.totalComics} 本 · {overview.totalFiles} 个文件</p>
              </div>
              <div
                role="progressbar" aria-label="缓存空间占用" aria-valuemin={0} aria-valuemax={100} aria-valuenow={usage}
                className="h-2 overflow-hidden rounded-full bg-pressed"
              >
                <div className={`h-full rounded-full ${bytes > CACHE_LIMIT ? "bg-warning" : "bg-control"}`} style={{ width: `${usage}%` }} />
              </div>
              <p className="text-xs text-ink-muted">
                {active ? "缓存中，停止或完成后可以清理。" : "超出 2 GB 时，清理超额会从最久未更新的漫画开始删除。"}
              </p>
            </div>
            <details className="rounded-md border border-line">
              <summary className="cursor-pointer px-3 py-2 text-sm font-medium text-ink">缓存详情</summary>
              {overview.items.length ? (
                <ul className="max-h-80 divide-y divide-line-soft overflow-auto border-t border-line">
                  {overview.items.map((item) => (
                    <li key={item.aid} className="flex items-center gap-2 px-3 py-2">
                      <div className="min-w-0 flex-1">
                        <div className="truncate text-sm font-medium text-ink" title={item.title ?? undefined}>{item.title || `漫画 ${item.aid}`}</div>
                        <div className="text-xs tabular-nums text-ink-muted">{formatBytes(item.bytes)} · {item.files} 个文件</div>
                      </div>
                      <button
                        type="button" className={`${ACTION_CLASS} shrink-0 text-danger`}
                        aria-label={`删除 ${item.title || `漫画 ${item.aid}`} 的缓存`}
                        disabled={active || pending !== null}
                        onClick={() => void load("api_read_cache_remove", item.aid)}
                      >
                        <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                        {pending === item.aid ? "删除中" : "删除"}
                      </button>
                    </li>
                  ))}
                </ul>
              ) : <p className="border-t border-line px-3 py-2 text-sm text-ink-muted">暂无阅读缓存</p>}
            </details>
          </>
        ) : !error && <p className="text-sm text-ink-muted">正在读取缓存…</p>}
      </section>
    </>
  );
}
