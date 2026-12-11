import { useEffect, useState } from "react";
import { Download } from "lucide-react";
import { formatBytes } from "../format/bytes";
import { useCacheDownloads } from "./CacheDownloads";
import type { CacheDownload } from "./CacheDownloads";

const STATUS: Record<CacheDownload["phase"], string> = {
  preparing: "正在准备章节",
  downloading: "正在缓存",
  stopping: "正在停止",
  completed: "缓存完成",
  cancelled: "已停止",
  failed: "缓存未全部完成",
};

function DownloadMetrics({ downloadedBytes, active }: { downloadedBytes: number; active: boolean }) {
  const { getMetrics } = useCacheDownloads();
  const [metrics, setMetrics] = useState(getMetrics);
  useEffect(() => {
    if (!active) return;
    const update = () => setMetrics(getMetrics());
    update();
    const timer = window.setInterval(update, 180);
    return () => window.clearInterval(timer);
  }, [active, getMetrics]);
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-ink-muted">
      {active && (
        <span aria-label="下载速度" className="whitespace-nowrap font-semibold tabular-nums text-ink">
          {Math.round(metrics.speed)} k/s
        </span>
      )}
      <span className="whitespace-nowrap tabular-nums">
        已下载 {formatBytes(active ? Math.max(downloadedBytes, metrics.bytes) : downloadedBytes)}
      </span>
    </div>
  );
}

export default function CacheDownloadPanel({ job, showTitle = false }: { job: CacheDownload; showTitle?: boolean }) {
  const { active, cancel, dismiss } = useCacheDownloads();
  const pageFraction = job.chapterPages ? job.chapterPagesDone / job.chapterPages : 0;
  // A chapter already counted as finished must not contribute twice.
  const completed = job.chapterPagesDone < job.chapterPages
    ? job.chaptersDone + pageFraction : job.chaptersDone;
  const percent = Math.min(100, Math.round((completed / job.chapterCount) * 100));
  const showPages = job.chapterPages > 0 && active;

  return (
    <section aria-label="缓存下载" className="min-w-0 space-y-3 rounded-lg border border-line bg-panel p-3 shadow-sm sm:p-4">
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          <div className="flex items-center gap-2 text-sm font-semibold text-ink">
            <Download className="h-4 w-4 shrink-0" aria-hidden="true" />
            <span>{STATUS[job.phase]}</span>
          </div>
          {showTitle && <p className="mt-1 line-clamp-2 break-words text-sm text-ink-secondary">{job.title}</p>}
          {job.range && <p className="mt-1 truncate text-xs text-ink-muted" title={job.range}>{job.range}</p>}
        </div>
        <button
          type="button"
          className="shrink-0 rounded-md border border-line px-3 py-1.5 text-xs text-ink-secondary hover:bg-subtle disabled:opacity-60"
          disabled={job.phase === "stopping"}
          onClick={active ? cancel : dismiss}
        >
          {active ? "停止缓存" : "关闭"}
        </button>
      </div>
      <div
        role="progressbar"
        aria-label="缓存进度"
        aria-valuenow={percent}
        aria-valuemin={0}
        aria-valuemax={100}
        className="h-2 overflow-hidden rounded-full bg-pressed"
      >
        <div
          className={`h-full rounded-full motion-safe:transition-[width] ${job.phase === "failed" ? "bg-warning" : "bg-success"}`}
          style={{ width: `${percent}%` }}
        />
      </div>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="min-w-0 text-xs text-ink-muted">
          {job.chapterLabel && active && <p className="break-words font-medium text-ink-secondary">{job.chapterLabel}</p>}
          <p className="tabular-nums">
            {job.range && `章节 ${job.chaptersDone}/${job.chapterCount} · `}
            {showPages ? `本话图片 ${job.chapterPagesDone}/${job.chapterPages}` : `已缓存 ${job.pagesCached} 张`}
          </p>
        </div>
        <DownloadMetrics key={job.id} downloadedBytes={job.downloadedBytes} active={active} />
      </div>
      {(job.chaptersFailed > 0 || job.pagesFailed > 0 || job.error) && (
        <p className="break-words text-xs text-danger">
          {job.chaptersFailed > 0 && `章节失败 ${job.chaptersFailed} 话`}
          {job.chaptersFailed > 0 && job.pagesFailed > 0 && " · "}
          {job.pagesFailed > 0 && `图片失败 ${job.pagesFailed} 张`}
          {job.error && (job.chaptersFailed > 0 || job.pagesFailed > 0 ? ` · ${job.error}` : job.error)}
        </p>
      )}
    </section>
  );
}
