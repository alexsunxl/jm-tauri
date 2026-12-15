import { useMemo, useState } from "react";
import useSWR from "swr";
import { ArrowLeft, BookOpen, Download, Loader2, Star } from "lucide-react";
import { Link } from "react-router-dom";
import type { Session } from "../auth/session";
import { isAuthExpiredError } from "../auth/errors";
import Button from "../components/Button";
import { getImgBase } from "../config/endpoints";
import { createReadingWork, formatChapterTitle, toNavigationId } from "../reading/navigation";
import type { OpenReader } from "../reading/album";
import { loadReadingAlbum } from "../reading/album";
import Loading from "../components/Loading";
import CoverImage from "../components/CoverImage";
import { onlineTagError, useOnlineFavoriteTags } from "../favorites/onlineTags";
import CacheDownloadPanel from "../cache/CacheDownloadPanel";
import { useCacheDownloads } from "../cache/CacheDownloads";
import { toText, normalizeAuthorList } from "../detail/displayText";
import { ComicComments } from "../detail/ComicComments";
import { useComicPageCount } from "../detail/useComicPageCount";
import { useComicProgress } from "../detail/useComicProgress";
import { DetailHeaderAction } from "../detail/DetailHeaderAction";
import { ComicFavoriteActions } from "../detail/ComicFavoriteActions";

function albumCoverUrl(aid: string) {
  return `${getImgBase()}/media/albums/${aid}_3x4.jpg`;
}

export default function ComicDetailPage(props: {
  session: Session;
  aid: string;
  onBack: () => void;
  onAuthExpired: () => void;
  onOpenSearch: (query: string) => void;
  onOpenTag: (tag: string) => void;
  onOpenReader: OpenReader;
}) {
  const [cacheChoice, setCacheChoice] = useState<{ aid: string; chapterId: string } | null>(null);
  const { job: cacheJob, active: cacheActive, start: startCacheDownload } = useCacheDownloads();

  const {
    data: albumData,
    error: albumError,
    isValidating,
    mutate,
  } = useSWR(
    ["album", props.aid, props.session.cookies],
    ([, aid, cookies]) => loadReadingAlbum(aid, cookies),
    {
      revalidateOnFocus: false,
      onError: (err) => {
        if (isAuthExpiredError(err)) {
          props.onAuthExpired();
        }
      },
    },
  );
  const album = albumData?.album ?? null;
  const usingOfflineAlbum = Boolean(albumData?.work.offline);
  const readingWork = useMemo(() => albumData?.work ?? createReadingWork(null, props.aid), [albumData, props.aid]);
  const rootAid = readingWork.workId || props.aid;
  const chapters = readingWork.chapters;
  const isSingle = Boolean(album) && readingWork.kind === "single";
  const showingCacheChoice = cacheChoice?.aid === rootAid && !cacheActive && Boolean(album);
  const selectedCacheIndex = cacheChoice?.aid === rootAid
    ? chapters.findIndex((chapter) => toNavigationId(chapter.id) === cacheChoice.chapterId)
    : -1;
  const selectedCacheChapter = chapters[Math.max(selectedCacheIndex, 0)];

  const coverUrl = useMemo(() => albumCoverUrl(rootAid), [rootAid]);

  const title = album?.name ?? `漫画 ${props.aid}`;
  const authorText = useMemo(() => toText(album?.author), [album?.author]);
  const authorList = useMemo(() => normalizeAuthorList(album?.author), [album?.author]);
  const tags = useMemo(() => Array.isArray(album?.tags)
    ? [...new Set(album.tags.filter((tag) => typeof tag === "string").map((tag) => tag.trim()).filter(Boolean))]
    : [], [album]);
  const onlineTags = useOnlineFavoriteTags(props.session, !usingOfflineAlbum && tags.length > 0);
  const favoritesByTag = new Set(onlineTags.tags?.map(({ tag }) => tag));
  const errorText =
    albumError && !isAuthExpiredError(albumError)
      ? albumError instanceof Error
        ? albumError.message
        : String(albumError)
      : "";
  const loading = isValidating && !album;
  const { comicPageCount, comicPageLoading } = useComicPageCount(rootAid, albumData, props.session.cookies);
  const { progress, progressChapter, openChapter, startOrResumeReading, clearProgress } = useComicProgress({
    aid: props.aid,
    albumData,
    readingWork,
    coverUrl,
    onOpenReader: props.onOpenReader,
  });

  function cacheFrom(startIndex: number) {
    if (!album || chapters.length === 0) return;
    if (startCacheDownload({
      aid: rootAid, title, coverUrl, album, chapters: chapters.slice(startIndex), single: isSingle,
      cookies: props.session.cookies, onAuthExpired: props.onAuthExpired,
    })) {
      setCacheChoice(null);
    }
  }

  function openCache() {
    if (isSingle) {
      cacheFrom(0);
    } else {
      setCacheChoice(showingCacheChoice ? null : { aid: rootAid, chapterId: toNavigationId(chapters[0]?.id) });
    }
  }

  return (
    <div className="safe-area-top min-h-screen bg-canvas p-4 text-ink sm:p-6">
      <div className="mx-auto flex w-full min-w-0 max-w-[900px] flex-col gap-4">
        <header className="space-y-3 rounded-lg border border-line bg-panel px-3 py-3 shadow-sm sm:px-4">
          <div className="grid grid-cols-[auto_minmax(0,1fr)] items-start gap-3">
            <button
              type="button"
              aria-label="返回"
              title="返回"
              className="grid h-11 w-11 place-items-center rounded-md border border-line bg-panel text-ink-secondary hover:bg-subtle"
              onClick={props.onBack}
            >
              <ArrowLeft className="h-5 w-5" aria-hidden="true" />
            </button>
            <div className="min-w-0">
              <div className="flex min-h-11 items-center">
                <h1 className="line-clamp-2 min-w-0 break-words text-base font-semibold leading-[1.375rem] text-ink" title={title}>
                  {title}
                </h1>
              </div>
              <div className="flex min-h-5 min-w-0 items-center gap-2">
                {authorText ? (
                  <span className="min-w-0 truncate text-xs text-ink-muted" title={authorText}>作者：{authorText}</span>
                ) : null}
                {usingOfflineAlbum ? (
                  <span className="shrink-0 rounded border border-warning-line bg-warning-soft px-1.5 text-xs font-medium text-warning">
                    离线缓存
                  </span>
                ) : null}
              </div>
            </div>
          </div>
          <div role="group" aria-label="漫画操作" className="grid grid-cols-3 gap-2 sm:grid-cols-[minmax(0,1.4fr)_repeat(3,minmax(0,1fr))]">
            <Button
              className="col-span-3 h-11 min-w-0 whitespace-nowrap rounded-md bg-control px-2 text-sm font-medium text-on-control hover:bg-control-hover disabled:opacity-60 sm:col-span-1"
              disabled={!album || !chapters.length}
              onClick={startOrResumeReading}
            >
              <BookOpen className="h-4 w-4 shrink-0" aria-hidden="true" />
              {progressChapter ? "继续阅读" : !album || isSingle || usingOfflineAlbum ? "阅读" : "从第1话开始"}
            </Button>
            <ComicFavoriteActions
              album={album}
              rootAid={rootAid}
              author={authorText}
              coverUrl={coverUrl}
              session={props.session}
              onAuthExpired={props.onAuthExpired}
              refreshAlbum={mutate}
            />
            <DetailHeaderAction
              icon={Download}
              label="一键缓存"
              busy={cacheActive && cacheJob?.aid === rootAid}
              disabled={!album || !chapters.length || cacheActive}
              onClick={openCache}
            />
          </div>
        </header>

        {errorText ? (
          <div className="rounded-lg border border-line bg-panel p-3 text-sm text-danger shadow-sm">
            {errorText}
          </div>
        ) : null}

        {showingCacheChoice && selectedCacheChapter && (
          <form
            aria-label="选择缓存范围"
            className="flex flex-wrap items-end justify-between gap-3 rounded-lg border border-line bg-panel p-3 shadow-sm sm:p-4"
            onSubmit={(event) => {
              event.preventDefault();
              cacheFrom(Math.max(selectedCacheIndex, 0));
            }}
          >
            <div className="min-w-0 flex-1 basis-full space-y-1.5 sm:basis-auto">
              <label htmlFor="cache-start-chapter" className="block text-sm font-medium text-ink">从哪一话开始缓存</label>
              <select
                id="cache-start-chapter"
                aria-describedby="cache-selected-range"
                className="w-full rounded-md border border-line bg-panel p-2 text-sm text-ink"
                value={toNavigationId(selectedCacheChapter.id)}
                onChange={(event) => setCacheChoice({ aid: rootAid, chapterId: event.target.value })}
              >
                {chapters.map((chapter) => (
                  <option key={toNavigationId(chapter.id)} value={toNavigationId(chapter.id)}>
                    {formatChapterTitle(chapter)}
                  </option>
                ))}
              </select>
              <p id="cache-selected-range" className="text-xs text-ink-muted">
                到最后一话，共 {chapters.length - Math.max(selectedCacheIndex, 0)} 话
              </p>
            </div>
            <div className="flex gap-2">
              <button type="button" className="rounded-md border border-line px-3 py-2 text-sm hover:bg-subtle" onClick={() => setCacheChoice(null)}>
                取消
              </button>
              <button type="submit" className="rounded-md bg-control px-3 py-2 text-sm font-medium text-on-control hover:bg-control-hover">
                开始缓存
              </button>
            </div>
          </form>
        )}
        {cacheJob?.aid === rootAid && !showingCacheChoice && <CacheDownloadPanel job={cacheJob} />}
        {cacheActive && cacheJob?.aid !== rootAid && (
          <p className="rounded-lg border border-line bg-panel p-3 text-sm text-ink-muted">
            另一本漫画正在缓存。<Link className="text-link hover:underline" to="/home/settings">查看缓存任务</Link>
          </p>
        )}

        {loading ? (
          <div className="rounded-lg border border-line bg-panel p-3 text-sm text-ink-muted shadow-sm">
            <Loading />
          </div>
        ) : null}

        {album ? (
          <div className="grid grid-cols-1 gap-4 md:grid-cols-[320px_1fr]">
            <div className="flex flex-col gap-3">
              <div className="rounded-lg border border-line bg-panel p-4 shadow-sm">
                <div className="mb-3 text-sm font-medium text-ink">封面</div>
                <CoverImage
                  src={coverUrl}
                  alt={title}
                  className="w-full rounded-md border border-line bg-subtle object-cover"
                />
              </div>

              <div className="rounded-lg border border-line bg-panel p-4 shadow-sm">
                <div className="mb-3 flex items-center justify-between">
                  <div className="text-sm font-medium text-ink">阅读记录</div>
                  <div className="flex items-center gap-2">
                    <button
                      type="button"
                      className="h-8 rounded-md border border-line bg-panel px-2 text-sm text-ink hover:bg-subtle disabled:opacity-60"
                      onClick={startOrResumeReading}
                      disabled={!progressChapter}
                    >
                      继续阅读
                    </button>
                    <button
                      type="button"
                      className="h-8 rounded-md border border-line bg-panel px-2 text-sm text-ink hover:bg-subtle"
                      onClick={clearProgress}
                    >
                      清除
                    </button>
                  </div>
                </div>
                <div className="space-y-1 text-sm text-ink-secondary">
                  <div>
                    最近阅读：{" "}
                    {progress?.updatedAt
                      ? new Date(progress.updatedAt).toLocaleString()
                      : "—"}
                  </div>
                  <div>
                    最近章节：{" "}
                    {progress?.chapterSort != null
                      ? `第${progress.chapterSort}话${progress.chapterName ? `：${progress.chapterName}` : ""}`
                      : "—"}
                  </div>
                  <div>
                    最近页：{" "}
                    {progress?.pageIndex != null ? `第${progress.pageIndex}页` : "—"}
                  </div>
                </div>
              </div>

              <div className="rounded-lg border border-line bg-panel p-4 shadow-sm">
                <div className="mb-3 text-sm font-medium text-ink">信息</div>
                <div className="space-y-1 text-sm text-ink-secondary">
                  <div>作品ID：{rootAid}</div>
                  {props.aid !== rootAid ? <div>入口ID：{props.aid}</div> : null}
                  <div>
                    类型：{isSingle ? "单话" : "多话"}
                    {!isSingle ? ` · 共 ${chapters.length} 话` : ""}
                  </div>
                  {isSingle ? (
                    <div className="flex items-center gap-2">
                      <span>漫画页数：</span>
                      {comicPageLoading ? (
                        <Loader2 className="h-3 w-3 animate-spin" />
                      ) : (
                        <span>{comicPageCount != null ? comicPageCount : "—"}</span>
                      )}
                    </div>
                  ) : null}
                  <div>点赞：{String(album.likes ?? "—")}</div>
                  <div>浏览：{String(album.total_views ?? "—")}</div>
                  <div>评论：{String(album.comment_total ?? "—")}</div>
                </div>
              </div>

              <div className="rounded-lg border border-line bg-panel p-4 shadow-sm">
                <div className="mb-3 text-sm font-medium text-ink">标签</div>
                {onlineTags.error ? (
                  <div className="mb-2 flex flex-wrap items-center gap-2 text-xs text-danger">
                    <span>收藏标签加载失败：{onlineTagError(onlineTags.error)}</span>
                    <button type="button" className="rounded-md border border-danger-line px-2 py-1 hover:bg-danger-soft"
                      onClick={() => void onlineTags.refresh()}>重试同步标签</button>
                  </div>
                ) : null}
                <div className="mb-2 flex flex-wrap items-center gap-2 text-sm text-ink-secondary">
                  {tags.length ? (
                    tags.map((t) => (
                      <span key={t} className="inline-flex max-w-full items-center overflow-hidden rounded-full border border-line bg-panel">
                        <button type="button" className="min-w-0 truncate px-2.5 py-1.5 text-xs text-ink-secondary hover:bg-subtle"
                          onClick={() => props.onOpenTag(t)}>{t}</button>
                        {onlineTags.signedIn ? (
                          <button type="button" aria-pressed={favoritesByTag.has(t)}
                            aria-label={`${favoritesByTag.has(t) ? "取消收藏标签" : "收藏标签"} ${t}`}
                            className={`shrink-0 border-l border-line p-2 hover:bg-subtle disabled:opacity-60 ${favoritesByTag.has(t) ? "text-warning" : "text-ink-muted"}`}
                            disabled={!onlineTags.tags || onlineTags.pendingTags.has(t)}
                            onClick={() => void onlineTags.setFavorite(t, !favoritesByTag.has(t))}>
                            <Star className={`h-3.5 w-3.5 ${favoritesByTag.has(t) ? "fill-current" : ""}`} aria-hidden="true" />
                          </button>
                        ) : null}
                      </span>
                    ))
                  ) : (
                    <span className="text-ink-subtle">—</span>
                  )}
                </div>
                <div className="mb-3 text-sm font-medium text-ink">作者</div>
                <div className="flex flex-wrap items-center gap-2 text-sm text-ink-secondary">
                  {authorList.length ? (
                    authorList.map((name) => (
                      <button
                        key={name}
                        type="button"
                        className="rounded-full border border-line bg-panel px-2 py-1 text-xs text-ink-secondary hover:bg-subtle"
                        onClick={() => props.onOpenSearch(name)}
                      >
                        {name}
                      </button>
                    ))
                  ) : (
                    <span className="text-ink-subtle">—</span>
                  )}
                </div>
              </div>
            </div>

            <div className="flex flex-col gap-4">
              <div className="rounded-lg border border-line bg-panel p-4 shadow-sm">
                <div className="mb-3 text-sm font-medium text-ink">简介</div>
                <div className="whitespace-pre-wrap text-sm text-ink-secondary">
                  {album.description || "—"}
                </div>

                <div className="mt-4 mb-2 text-sm font-medium text-ink">章节</div>
                <div className="flex flex-wrap gap-2">
                  {chapters.length ? (
                    chapters.map((c) => (
                      <button
                        key={toNavigationId(c.id)}
                        type="button"
                        className="inline-flex items-center rounded-md border border-line bg-panel px-3 py-2 text-sm text-ink hover:bg-subtle"
                        onClick={() => openChapter(c, 1)}
                      >
                        {isSingle ? "阅读" : formatChapterTitle(c)}
                      </button>
                    ))
                  ) : (
                    <div className="text-sm text-ink-muted">暂无章节信息</div>
                  )}
                </div>
              </div>

              <ComicComments
                key={rootAid}
                rootAid={rootAid}
                session={props.session}
                usingOfflineAlbum={usingOfflineAlbum}
                onAuthExpired={props.onAuthExpired}
                refreshAlbum={mutate}
              />
            </div>
          </div>
        ) : null}
      </div>
    </div>
  );
}
