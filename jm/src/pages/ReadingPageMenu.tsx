import { Bookmark, Home, ArrowLeft, X } from "lucide-react";
import { formatChapterTitle, toNavigationId } from "../reading/navigation";
import type { ChapterNavItem } from "../reading/navigation";

function ChapterNavBar(props: {
  chapters: ChapterNavItem[];
  chapterId: string;
  onOpenChapter: (chapterId: string, chapterTitle: string) => void;
}) {
  if (props.chapters.length <= 1) return null;
  const list = [...props.chapters].sort((a, b) => Number(a.sort ?? 0) - Number(b.sort ?? 0));
  const currentId = props.chapterId;
  const curIdx = list.findIndex((c) => toNavigationId(c.id) === currentId);
  const prev = curIdx > 0 ? list[curIdx - 1] : null;
  const next = curIdx >= 0 && curIdx < list.length - 1 ? list[curIdx + 1] : null;
  return (
    <div className="mt-4 w-full">
      <div className="flex items-center justify-between gap-3">
        <button
          type="button"
          className="h-10 flex-1 rounded-md border border-line bg-panel px-3 text-sm font-medium text-ink hover:bg-subtle disabled:opacity-50"
          disabled={!prev}
          onClick={() => {
            if (!prev) return;
            props.onOpenChapter(toNavigationId(prev.id), formatChapterTitle(prev));
          }}
        >
          上一话{prev ? ` · ${formatChapterTitle(prev)}` : ""}
        </button>
        <button
          type="button"
          className="h-10 flex-1 rounded-md border border-line bg-panel px-3 text-sm font-medium text-ink hover:bg-subtle disabled:opacity-50"
          disabled={!next}
          onClick={() => {
            if (!next) return;
            props.onOpenChapter(toNavigationId(next.id), formatChapterTitle(next));
          }}
        >
          下一话{next ? ` · ${formatChapterTitle(next)}` : ""}
        </button>
      </div>
    </div>
  );
}

type ReadingPageMenuProps = {
  visible: boolean;
  chapterTitle: string;
  chapters: ChapterNavItem[];
  chapterId: string;
  onOpenChapter: (chapterId: string, chapterTitle: string) => void;
  localFavBusy: boolean;
  isLocalFav: boolean;
  onToggleLocalFav: () => void;
  onGoHome: () => void;
  onBack: () => void;
  backLabel?: string;
  onClose: () => void;
  localScale: number | null;
  effectiveScale: number;
  minScalePercent: number;
  maxScalePercent: number;
  defaultScalePercent: number;
  onLocalScaleChange: (value: number) => void;
  onLocalScaleReset: () => void;
  onLocalScaleFollow: () => void;
  wheelMultiplier: number;
  onWheelMultiplierChange: (value: number) => void;
  continuousReading: boolean;
  onContinuousReadingChange: (enabled: boolean) => void;
};

export default function ReadingPageMenu(props: ReadingPageMenuProps) {
  return (
    <div
      className={[
        "fixed left-0 right-0 bottom-0 z-50 transition-all duration-200",
        props.visible
          ? "pointer-events-auto translate-y-0 opacity-100"
          : "pointer-events-none translate-y-2 opacity-0",
      ].join(" ")}
    >
      <div className="mx-auto w-full min-w-0 max-w-[900px]" onClick={(e) => e.stopPropagation()}>
        <div className="relative rounded-lg border border-line bg-panel p-4 shadow-sm">
          <button
            type="button"
            className="absolute right-3 top-3 rounded-full p-1 text-ink-subtle hover:bg-canvas hover:text-ink-secondary sm:hidden"
            onClick={(ev) => {
              ev.stopPropagation();
              props.onClose();
            }}
          >
            <X className="h-4 w-4" />
          </button>
          <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
            <div className="flex flex-col">
              <div className="text-base font-semibold text-ink">阅读</div>
              {props.chapterTitle ? <div className="text-sm text-ink-muted">{props.chapterTitle}</div> : null}
            </div>
            <div className="flex flex-wrap items-center gap-2 sm:flex-nowrap">
              <button
                type="button"
                className="flex h-9 items-center justify-center rounded-md border border-line bg-panel px-3 text-sm font-medium text-ink hover:bg-subtle disabled:opacity-60"
                disabled={props.localFavBusy}
                onClick={(ev) => {
                  ev.stopPropagation();
                  props.onToggleLocalFav();
                }}
              >
                <span className="inline-flex items-center gap-1">
                  <Bookmark className="h-4 w-4" />
                  {props.isLocalFav ? "取消本地" : "本地收藏"}
                </span>
              </button>
              <button
                type="button"
                className="flex h-9 items-center justify-center rounded-md border border-line bg-panel px-3 text-sm font-medium text-ink hover:bg-subtle"
                onClick={(ev) => {
                  ev.stopPropagation();
                  props.onGoHome();
                }}
              >
                <span className="inline-flex items-center gap-1">
                  <Home className="h-4 w-4" />
                  返回主页
                </span>
              </button>
              <button
                type="button"
                className="flex h-9 items-center justify-center rounded-md border border-line bg-panel px-3 text-sm font-medium text-ink hover:bg-subtle"
                onClick={(ev) => {
                  ev.stopPropagation();
                  props.onBack();
                }}
              >
                <span className="inline-flex items-center gap-1">
                  <ArrowLeft className="h-4 w-4" />
                  {props.backLabel ?? "返回详情"}
                </span>
              </button>
            </div>
          </div>
          <ChapterNavBar
            chapters={props.chapters}
            chapterId={props.chapterId}
            onOpenChapter={props.onOpenChapter}
          />
          <label className="mt-3 flex cursor-pointer items-center justify-between gap-3 rounded-md border border-line px-3 py-2">
            <span className="min-w-0">
              <span className="block text-sm font-medium text-ink">连续阅读</span>
              <span className="block text-xs text-ink-subtle">相邻章节预加载并保留滚动边界</span>
            </span>
            <input
              type="checkbox"
              checked={props.continuousReading}
              onChange={(event) => props.onContinuousReadingChange(event.currentTarget.checked)}
              className="h-4 w-4 flex-none accent-control"
            />
          </label>
          <div className="mt-3 hidden sm:block">
            <div className="text-sm text-ink-secondary">
              当前漫画大小（局部）：{" "}
              <span className="font-medium text-ink">
                {props.localScale != null ? Math.round(props.localScale * 100) : 100}%
              </span>
              <span className="ml-2 text-xs text-ink-subtle">
                实际 {Math.round(props.effectiveScale * 100)}%
              </span>
            </div>
            <input
              type="range"
              min={props.minScalePercent}
              max={props.maxScalePercent}
              step={5}
              value={Math.round((props.localScale ?? 1) * 100)}
              onChange={(e) => {
                const v = Number(e.currentTarget.value) / 100;
                props.onLocalScaleChange(v);
              }}
              className="mt-2 w-full"
            />
            <div className="mt-2 flex items-center gap-2">
              <button
                type="button"
                className="h-8 rounded-md border border-line bg-panel px-2 text-xs hover:bg-subtle"
                onClick={props.onLocalScaleReset}
              >
                重置局部（{props.defaultScalePercent}%）
              </button>
              <button
                type="button"
                className="h-8 rounded-md border border-line bg-panel px-2 text-xs hover:bg-subtle"
                onClick={props.onLocalScaleFollow}
              >
                跟随全局
              </button>
            </div>
          </div>

          <div className="mt-4 hidden sm:block">
            <div className="text-sm text-ink-secondary">
              滚动倍率（全局）：{" "}
              <span className="font-medium text-ink">
                {props.wheelMultiplier.toFixed(1)}x
              </span>
            </div>
            <input
              type="range"
              min={1}
              max={6}
              step={0.1}
              value={props.wheelMultiplier}
              onChange={(e) => props.onWheelMultiplierChange(Number(e.currentTarget.value))}
              className="mt-2 w-full"
            />
            <div className="mt-2 flex items-center gap-2 text-xs text-ink-subtle">
              <div>1.0x</div>
              <div>6.0x</div>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
