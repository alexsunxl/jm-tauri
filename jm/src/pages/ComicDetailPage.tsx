import { useCallback, useEffect, useMemo, useState } from "react";
import type { ReactNode } from "react";
import useSWR from "swr";
import { ArrowLeft, BookOpen, Bookmark, Download, Heart, Loader2, Star } from "lucide-react";
import type { LucideIcon } from "lucide-react";

import type { Session } from "../auth/session";
import { isAuthExpiredError } from "../auth/errors";
import Button from "../components/Button";
import { useToast } from "../components/Toast";
import { getImgBase } from "../config/endpoints";
import {
  clearReadProgressAliases,
  coalesceReadProgress,
  getReadProgress,
} from "../reading/progress";
import type { ReadProgress } from "../reading/progress";
import {
  createReadingTarget,
  createReadingWork,
  formatChapterTitle,
  toNavigationId,
} from "../reading/navigation";
import type { ReadingTarget } from "../reading/navigation";
import Loading from "../components/Loading";
import CoverImage from "../components/CoverImage";
import { onlineTagError, useOnlineFavoriteTags } from "../favorites/onlineTags";

type Album = {
  id: string | number;
  series_id?: string | number;
  name?: string;
  author?: unknown;
  tags?: string[];
  description?: string;
  is_favorite?: boolean;
  likes?: number | string;
  total_views?: number | string;
  total_photos?: number | string;
  comment_total?: number | string;
  images?: unknown[];
  series?: Array<{
    id: string | number;
    sort?: string | number;
    name?: string;
  }>;
};

type ComicExtraEntry = {
  id: string;
  pageCount: number;
  updatedAt: number;
};

function positivePageCount(value: number | string | null | undefined): number | null {
  const count = typeof value === "string" ? Number(value) : value;
  return typeof count === "number" && Number.isSafeInteger(count) && count > 0 ? count : null;
}

type OfflineChapterMeta = {
  chapter?: unknown | null;
  scrambleId?: number | null;
  segmentNums?: number[];
  updatedAt?: number;
};

type OfflineCacheMeta = {
  aid: string;
  album?: unknown | null;
  chapters?: Record<string, OfflineChapterMeta>;
  updatedAt?: number;
};

type CommentExpInfo = {
  level_name?: unknown;
  level?: unknown;
};

type CommentItem = {
  CID?: unknown;
  UID?: unknown;
  username?: unknown;
  photo?: unknown;
  content?: unknown;
  likes?: unknown;
  addtime?: unknown;
  replys?: unknown;
  expinfo?: CommentExpInfo;
};

function toId(v: unknown): string {
  if (typeof v === "string") return v;
  if (typeof v === "number") return String(v);
  return "";
}

function toText(v: unknown): string {
  if (typeof v === "string") return v;
  if (typeof v === "number") return String(v);
  if (Array.isArray(v)) return v.map((x) => toText(x)).filter(Boolean).join(", ");
  return "";
}

function splitAuthors(raw: string): string[] {
  return raw
    .split(/[、,，]/)
    .map((s) => s.trim())
    .filter(Boolean);
}

function normalizeAuthorList(v: unknown): string[] {
  if (Array.isArray(v)) {
    const out: string[] = [];
    for (const item of v) {
      const text = toText(item);
      if (!text) continue;
      out.push(...splitAuthors(text));
    }
    return out;
  }
  if (typeof v === "string") return splitAuthors(v);
  if (typeof v === "number") return [String(v)];
  return [];
}

function commentId(item: CommentItem): string {
  return toId((item as any)?.CID ?? (item as any)?.cid ?? (item as any)?.comment_id ?? (item as any)?.commentId);
}

function commentUserName(item: CommentItem): string {
  const name = (item as any)?.username;
  if (typeof name === "string" && name.trim()) return name.trim();
  return "用户";
}

function commentAvatar(item: CommentItem): string {
  const photo = (item as any)?.photo;
  if (typeof photo !== "string") return "";
  if (photo === "nopic-Male.gif" || photo === "nopic-Female.gif") return "";
  return `${getImgBase()}/media/users/${photo}`;
}

function commentLevelText(item: CommentItem): string {
  const info = (item as any)?.expinfo;
  const levelName = typeof info?.level_name === "string" ? info.level_name.trim() : "";
  const levelRaw = info?.level;
  const levelText = typeof levelRaw === "number" || typeof levelRaw === "string" ? String(levelRaw) : "";
  if (levelName && levelText) return `${levelName} · LV${levelText}`;
  if (levelName) return levelName;
  if (levelText) return `LV${levelText}`;
  return "";
}

function commentReplies(item: CommentItem): CommentItem[] {
  const list = (item as any)?.replys ?? (item as any)?.replies;
  return Array.isArray(list) ? (list as CommentItem[]) : [];
}

function sanitizeCommentImageSrc(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return "";
  const lower = trimmed.toLowerCase();
  if (lower.startsWith("javascript:") || lower.startsWith("data:")) return "";
  if (trimmed.startsWith("//")) return `https:${trimmed}`;
  if (trimmed.startsWith("http://") || trimmed.startsWith("https://")) return trimmed;
  if (trimmed.startsWith("/")) return `${getImgBase()}${trimmed}`;
  return `${getImgBase()}/${trimmed.replace(/^\.\//, "")}`;
}

function renderCommentContent(raw: unknown): ReactNode {
  const text = toText(raw);
  if (!text) return "";
  if (!/[<&]/.test(text)) return text;
  try {
    const doc = new DOMParser().parseFromString(text, "text/html");
    const nodes: ReactNode[] = [];
    let imgIndex = 0;
    const pushText = (val: string) => {
      if (!val) return;
      nodes.push(val);
    };
    const pushBreak = () => {
      if (!nodes.length) return;
      const last = nodes[nodes.length - 1];
      if (typeof last === "string") {
        if (!last.endsWith("\n")) {
          nodes[nodes.length - 1] = `${last}\n`;
        }
        return;
      }
      nodes.push("\n");
    };
    const walk = (node: Node) => {
      if (node.nodeType === Node.TEXT_NODE) {
        pushText(node.textContent ?? "");
        return;
      }
      if (node.nodeType !== Node.ELEMENT_NODE) return;
      const el = node as Element;
      const tag = el.tagName.toLowerCase();
      if (tag === "br") {
        pushBreak();
        return;
      }
      if (tag === "img") {
        const rawSrc = el.getAttribute("src") ?? el.getAttribute("data-src") ?? "";
        const src = sanitizeCommentImageSrc(rawSrc);
        if (src) {
          nodes.push(
            <img
              key={`comment-img-${imgIndex++}`}
              src={src}
              alt="comment"
              className="mt-2 max-w-full rounded-md border border-line"
              loading="lazy"
              referrerPolicy="no-referrer"
            />,
          );
          pushBreak();
        }
        return;
      }
      const isBlock = ["div", "p", "section", "article", "li", "ul", "ol"].includes(tag);
      if (isBlock) pushBreak();
      el.childNodes.forEach(walk);
      if (isBlock) pushBreak();
    };
    doc.body.childNodes.forEach(walk);
    return nodes.length ? nodes : text.replace(/<[^>]*>/g, "");
  } catch {
    return text.replace(/<[^>]*>/g, "");
  }
}

function albumCoverUrl(aid: string) {
  return `${getImgBase()}/media/albums/${aid}_3x4.jpg`;
}

function normalizeImgUrl(p: string, chapterId: string) {
  if (!p) return "";
  if (p.startsWith("http://") || p.startsWith("https://")) return p;
  const base = getImgBase();
  if (p.startsWith("/")) return `${base}${p}`;
  return `${base}/media/photos/${chapterId}/${p}`;
}

function numKey(s: string): number | null {
  const m = s.match(/\d+/);
  if (!m) return null;
  const n = Number(m[0]);
  return Number.isFinite(n) ? n : null;
}

function pictureNameFromPath(p: string): string {
  const base = p.split("/").pop() ?? p;
  return base.split(".")[0] ?? "";
}

function DetailHeaderAction({ icon: Icon, label, busy, disabled, pressed, onClick, title }: {
  icon: LucideIcon;
  label: string;
  busy: boolean;
  disabled?: boolean;
  pressed?: boolean;
  onClick: () => void;
  title?: string;
}) {
  return (
    <button
      type="button"
      className="flex h-12 min-w-0 flex-col items-center justify-center gap-1 whitespace-nowrap rounded-md border border-line bg-panel px-1 text-xs font-medium leading-none text-ink hover:bg-subtle disabled:opacity-60 aria-pressed:border-line-strong aria-pressed:bg-pressed aria-pressed:text-ink-strong sm:h-11 sm:flex-row sm:gap-2 sm:text-sm"
      disabled={disabled || busy}
      aria-busy={busy || undefined}
      aria-pressed={pressed}
      onClick={onClick}
      title={title}
    >
      {busy ? (
        <Loader2 className="h-4 w-4 shrink-0 motion-safe:animate-spin" aria-hidden="true" />
      ) : (
        <Icon className={`h-4 w-4 shrink-0 ${pressed ? "fill-current" : ""}`} aria-hidden="true" />
      )}
      <span>{label}</span>
    </button>
  );
}

export default function ComicDetailPage(props: {
  session: Session;
  aid: string;
  onBack: () => void;
  onAuthExpired: () => void;
  onOpenSearch: (query: string) => void;
  onOpenTag: (tag: string) => void;
  onOpenReader: (target: ReadingTarget, startPage?: number) => void;
}) {
  const [toggleBusy, setToggleBusy] = useState(false);
  const [localFavBusy, setLocalFavBusy] = useState(false);
  const [isLocalFav, setIsLocalFav] = useState(false);
  const [usingOfflineAlbum, setUsingOfflineAlbum] = useState(false);
  const [progress, setProgress] = useState<ReadProgress | null>(() => getReadProgress(props.aid));
  const [comicPageCount, setComicPageCount] = useState<number | null>(null);
  const [comicPageLoading, setComicPageLoading] = useState(false);
  const [cacheDownloading, setCacheDownloading] = useState(false);
  const [cacheProgress, setCacheProgress] = useState<{ done: number; total: number; failed: number } | null>(null);
  const [commentPage, setCommentPage] = useState(1);
  const [commentInput, setCommentInput] = useState("");
  const [commentReplyTo, setCommentReplyTo] = useState<CommentItem | null>(null);
  const [commentBusy, setCommentBusy] = useState(false);
  const [commentActionError, setCommentActionError] = useState("");
  const [commentPageSize, setCommentPageSize] = useState(0);
  const { showToast } = useToast();

  const {
    data: albumData,
    error: albumError,
    isValidating,
    mutate,
  } = useSWR(
    ["album", props.aid, props.session.cookies],
    async ([, aid, cookies]) => {
      const { invoke } = await import("@tauri-apps/api/core");
      const cacheAid = String(aid);
      try {
        const raw = await invoke<unknown>("api_album", { id: aid, cookies });
        setUsingOfflineAlbum(false);
        const work = createReadingWork(raw as Album, cacheAid);
        void invoke("api_read_offline_cache_upsert_album", {
          aid: work.workId || cacheAid,
          album: raw,
        }).catch(() => {
          // ignore offline metadata write failures
        });
        return raw;
      } catch (e) {
        const cached = await invoke<OfflineCacheMeta | null>("api_read_offline_cache_get", {
          aid: cacheAid,
        }).catch(() => null);
        if (cached?.album) {
          setUsingOfflineAlbum(true);
          return cached.album;
        }
        throw e;
      }
    },
    {
      revalidateOnFocus: false,
      onError: (err) => {
        if (isAuthExpiredError(err)) {
          props.onAuthExpired();
        }
      },
    },
  );
  const album = (albumData as Album) ?? null;
  const readingWork = useMemo(() => createReadingWork(album, props.aid), [album, props.aid]);
  const rootAid = readingWork.workId || props.aid;
  const chapters = readingWork.chapters;
  const isSingle = Boolean(album) && readingWork.kind === "single";

  const coverUrl = useMemo(() => albumCoverUrl(rootAid), [rootAid]);

  const {
    data: commentData,
    error: commentError,
    isValidating: commentValidating,
    mutate: mutateComments,
  } = useSWR(
    album && rootAid && !usingOfflineAlbum ? ["comments", rootAid, commentPage, props.session.cookies] : null,
    async ([, aid, page, cookies]) => {
      const { invoke } = await import("@tauri-apps/api/core");
      return invoke<any>("api_comments", {
        aid: String(aid),
        page: String(page),
        cookies,
      });
    },
    {
      keepPreviousData: true,
      revalidateOnFocus: false,
      onError: (err) => {
        if (isAuthExpiredError(err)) {
          props.onAuthExpired();
        }
      },
    },
  );

  useEffect(() => {
    setUsingOfflineAlbum(false);
    setProgress(getReadProgress(props.aid));
  }, [props.aid]);

  useEffect(() => {
    setCommentPage(1);
    setCommentInput("");
    setCommentReplyTo(null);
    setCommentActionError("");
    setCommentPageSize(0);
  }, [rootAid]);

  useEffect(() => {
    let cancelled = false;
    const run = async () => {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        const ok = await invoke<boolean>("api_local_favorite_has", { aid: rootAid });
        if (!cancelled) setIsLocalFav(Boolean(ok));
      } catch {
        if (!cancelled) setIsLocalFav(false);
      }
    };
    void run();
    return () => {
      cancelled = true;
    };
  }, [rootAid]);

  const title = album?.name ?? `漫画 ${props.aid}`;
  const authorText = useMemo(() => toText(album?.author), [album?.author]);
  const authorList = useMemo(() => normalizeAuthorList(album?.author), [album?.author]);
  const tags = useMemo(() => Array.isArray(album?.tags)
    ? [...new Set(album.tags.filter((tag) => typeof tag === "string").map((tag) => tag.trim()).filter(Boolean))]
    : [], [album]);
  const onlineTags = useOnlineFavoriteTags(props.session, tags.length > 0);
  const favoritesByTag = new Set(onlineTags.tags?.map(({ tag }) => tag));
  const singleChapterId = useMemo(() => {
    if (!isSingle) return "";
    return toNavigationId(chapters[0]?.id) || rootAid;
  }, [chapters, isSingle, rootAid]);
  const albumPageCount = positivePageCount(album?.total_photos);
  const errorText =
    albumError && !isAuthExpiredError(albumError)
      ? albumError instanceof Error
        ? albumError.message
        : String(albumError)
      : "";
  const loading = isValidating && !album;
  const commentErrorText =
    commentError && !isAuthExpiredError(commentError)
      ? commentError instanceof Error
        ? commentError.message
        : String(commentError)
      : "";
  const commentLoading = commentValidating && !commentData;
  const commentList: CommentItem[] = Array.isArray(commentData?.list) ? commentData.list : [];
  const commentTotal = useMemo(() => {
    const raw = commentData?.total ?? commentData?.count ?? commentData?.total_num;
    if (raw == null) return null;
    const num = Number(raw);
    return Number.isFinite(num) ? num : null;
  }, [commentData]);
  const commentMaxPage = useMemo(() => {
    const raw = commentData?.page_count ?? commentData?.pageCount ?? commentData?.pages;
    const num = Number(raw);
    if (Number.isFinite(num) && num > 0) return num;
    const total = commentTotal;
    const pageSize = commentPageSize || commentList.length;
    if (total != null && pageSize > 0) return Math.max(1, Math.ceil(total / pageSize));
    return null;
  }, [commentData, commentList.length, commentPageSize, commentTotal]);
  const commentHasNext = useMemo(() => {
    if (commentMaxPage != null) return commentPage < commentMaxPage;
    return commentList.length > 0;
  }, [commentList.length, commentMaxPage, commentPage]);

  useEffect(() => {
    if (commentList.length > commentPageSize) {
      setCommentPageSize(commentList.length);
    }
  }, [commentList.length, commentPageSize]);

  useEffect(() => {
    if (!album || !rootAid) return;
    try {
      const result = coalesceReadProgress(rootAid, readingWork.aliases, {
        title: album.name,
        coverUrl,
      });
      setProgress(result.progress);
      if (!result.progress) return;
      void (async () => {
        try {
          const { invoke } = await import("@tauri-apps/api/core");
          await invoke("api_read_progress_upsert", { entry: result.progress });
          await Promise.all(
            result.removedAids.map((aid) => invoke("api_read_progress_clear", { aid })),
          );
        } catch {
          // ignore native progress migration failures
        }
      })();
    } catch {
      // ignore unavailable localStorage
    }
  }, [album, coverUrl, readingWork.aliases, rootAid]);

  useEffect(() => {
    let cancelled = false;
    const run = async () => {
      if (!isSingle || !rootAid || !singleChapterId) {
        setComicPageCount(null);
        setComicPageLoading(false);
        return;
      }
      setComicPageCount(albumPageCount);
      setComicPageLoading(true);
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        const cached = await invoke<ComicExtraEntry | null>("api_comic_extra_get", { id: rootAid }).catch(() => null);
        if (cancelled) return;
        const cachedCount = positivePageCount(cached?.pageCount);
        if (cachedCount != null) {
          setComicPageCount(cachedCount);
          return;
        }
        const count = await invoke<number | null>("api_comic_page_count", {
          id: rootAid,
          chapterId: singleChapterId,
          cookies: props.session.cookies,
        });
        if (cancelled) return;
        setComicPageCount(positivePageCount(count) ?? albumPageCount);
      } catch {
        if (!cancelled) setComicPageCount(albumPageCount);
      } finally {
        if (!cancelled) setComicPageLoading(false);
      }
    };
    void run();
    return () => {
      cancelled = true;
    };
  }, [albumPageCount, isSingle, props.session.cookies, rootAid, singleChapterId]);

  const openChapter = useCallback(
    (chapter: (typeof chapters)[number], startPage = 1) => {
      const target = createReadingTarget(readingWork, chapter);
      if (!target) return;
      props.onOpenReader(target, startPage);
    },
    [props.onOpenReader, readingWork],
  );

  const progressChapter = useMemo(() => {
    if (!progress?.chapterId) return null;
    return chapters.find((chapter) => toNavigationId(chapter.id) === progress.chapterId) ?? null;
  }, [chapters, progress?.chapterId]);

  const jumpToProgress = useCallback(() => {
    if (!progressChapter) return;
    openChapter(progressChapter, progress?.pageIndex ?? 1);
  }, [openChapter, progress?.pageIndex, progressChapter]);

  const startOrResumeReading = useCallback(() => {
    const chapter = progressChapter ?? chapters[0];
    if (!chapter) return;
    openChapter(chapter, progressChapter ? progress?.pageIndex ?? 1 : 1);
  }, [chapters, openChapter, progress?.pageIndex, progressChapter]);

  const clearProgress = useCallback(() => {
    try {
      clearReadProgressAliases(readingWork.aliases);
      setProgress(null);
      void (async () => {
        try {
          const { invoke } = await import("@tauri-apps/api/core");
          await Promise.all(
            readingWork.aliases.map((aid) => invoke("api_read_progress_clear", { aid })),
          );
        } catch {
          // ignore
        }
      })();
      showToast({ ok: true, text: "已清除阅读记录" });
    } catch {
      showToast({ ok: false, text: "清除失败（localStorage不可用）" });
    }
  }, [readingWork.aliases, showToast]);

  const toggleFavorite = useCallback(async () => {
    if (!album) return;
    const wasFavorite = Boolean(album.is_favorite);
    setToggleBusy(true);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("api_favorite_toggle", { aid: rootAid, cookies: props.session.cookies });
      await mutate();
      showToast({
        ok: true,
        text: wasFavorite ? "已取消收藏" : "已添加到收藏",
      });
    } catch (e) {
      if (isAuthExpiredError(e)) {
        props.onAuthExpired();
        return;
      }
      const msg = e instanceof Error ? e.message : String(e);
      showToast({ ok: false, text: `收藏操作失败：${msg}` });
    } finally {
      setToggleBusy(false);
    }
  }, [album, mutate, props.onAuthExpired, props.session.cookies, rootAid, showToast]);

  const toggleLocalFavorite = useCallback(async () => {
    setLocalFavBusy(true);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const nowFav = await invoke<boolean>("api_local_favorite_toggle", {
        aid: rootAid,
        title: album?.name ?? "",
        author: authorText,
        coverUrl,
      });
      setIsLocalFav(Boolean(nowFav));
      showToast({
        ok: true,
        text: nowFav ? "已添加到本地收藏" : "已取消本地收藏",
      });
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      showToast({ ok: false, text: `本地收藏失败：${msg}` });
    } finally {
      setLocalFavBusy(false);
    }
  }, [album?.name, authorText, coverUrl, rootAid, showToast]);

  const cacheAll = useCallback(async () => {
    if (!album || chapters.length === 0) return;
    setCacheDownloading(true);
    setCacheProgress({ done: 0, total: 0, failed: 0 });
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const cacheAid = rootAid;
      void invoke("api_cover_cache", { url: coverUrl }).catch(() => {
        // best-effort cover cache for offline detail display
      });
      await invoke("api_read_offline_cache_upsert_album", {
        aid: cacheAid,
        album,
      });
      let done = 0;
      let failed = 0;
      let total = 0;
      const cacheJobs: Array<{ chapterId: string; images: string[]; nums: number[] }> = [];
      for (const chapter of chapters) {
        const chapterId = toId(chapter.id) || rootAid;
        if (!chapterId) continue;
        const [raw, scramble] = await Promise.all([
          invoke<any>("api_chapter", { id: chapterId, cookies: props.session.cookies }),
          invoke<number>("api_chapter_scramble_id", { id: chapterId }).catch(() => 220980),
        ]);
        const imagePaths = Array.isArray(raw?.images) ? raw.images.filter((x: unknown): x is string => typeof x === "string") : [];
        const sorted = [...imagePaths].sort((a, b) => {
          const na = numKey(a);
          const nb = numKey(b);
          if (na == null && nb == null) return a.localeCompare(b);
          if (na == null) return 1;
          if (nb == null) return -1;
          return na - nb;
        });
        const nums = await invoke<number[]>("api_segmentation_nums", {
          epsId: chapterId,
          scrambleId: scramble,
          pictureNames: sorted.map(pictureNameFromPath),
        });
        await invoke("api_read_offline_cache_upsert_chapter", {
          aid: cacheAid,
          chapterId,
          chapter: raw,
          scrambleId: scramble,
          segmentNums: nums,
        });
        total += sorted.length;
        cacheJobs.push({ chapterId, images: sorted, nums });
      }
      setCacheProgress({ done, total, failed });
      for (const job of cacheJobs) {
        for (let i = 0; i < job.images.length; i += 1) {
          try {
            await invoke<string>("api_image_descramble_file", {
              url: normalizeImgUrl(job.images[i], job.chapterId),
              num: job.nums[i] ?? 0,
              aid: cacheAid,
              readKey: undefined,
            });
          } catch {
            failed += 1;
          } finally {
            done += 1;
            setCacheProgress({ done, total, failed });
          }
        }
      }
      await invoke("api_read_cache_refresh");
      showToast({ ok: failed === 0, text: failed === 0 ? "缓存下载完成" : `缓存完成，失败 ${failed} 张` });
    } catch (e) {
      if (isAuthExpiredError(e)) {
        props.onAuthExpired();
        return;
      }
      const msg = e instanceof Error ? e.message : String(e);
      showToast({ ok: false, text: `缓存失败：${msg}` });
    } finally {
      setCacheDownloading(false);
    }
  }, [album, chapters, coverUrl, props.onAuthExpired, props.session.cookies, rootAid, showToast]);

  const sendComment = useCallback(async () => {
    const text = commentInput.trim();
    if (!text) {
      showToast({ ok: false, text: "请输入评论内容" });
      return;
    }
    if (!rootAid) return;
    setCommentBusy(true);
    setCommentActionError("");
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const replyId = commentReplyTo ? commentId(commentReplyTo) : "";
      await invoke("api_comment_send", {
        aid: rootAid,
        comment: text,
        commentId: replyId || undefined,
        cookies: props.session.cookies,
      });
      setCommentInput("");
      setCommentReplyTo(null);
      setCommentPage(1);
      await Promise.all([mutateComments(), mutate()]);
      showToast({ ok: true, text: "评论已发送" });
    } catch (e) {
      if (isAuthExpiredError(e)) {
        props.onAuthExpired();
        return;
      }
      const msg = e instanceof Error ? e.message : String(e);
      setCommentActionError(msg);
      showToast({ ok: false, text: `发表评论失败：${msg}` });
    } finally {
      setCommentBusy(false);
    }
  }, [
    commentInput,
    commentReplyTo,
    mutate,
    mutateComments,
    props.onAuthExpired,
    props.session.cookies,
    rootAid,
    showToast,
  ]);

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
              {progressChapter ? "继续阅读" : !album || isSingle ? "阅读" : "从第1话开始"}
            </Button>
            <DetailHeaderAction
              icon={Bookmark}
              label="本地收藏"
              busy={localFavBusy}
              pressed={isLocalFav}
              onClick={toggleLocalFavorite}
              title="仅保存到本机，不影响在线收藏"
            />
            <DetailHeaderAction
              icon={Heart}
              label="在线收藏"
              busy={toggleBusy}
              pressed={Boolean(album?.is_favorite)}
              disabled={!album}
              onClick={toggleFavorite}
            />
            <DetailHeaderAction
              icon={Download}
              label="一键缓存"
              busy={cacheDownloading}
              disabled={!album || !chapters.length}
              onClick={cacheAll}
            />
          </div>
        </header>

        {errorText ? (
          <div className="rounded-lg border border-line bg-panel p-3 text-sm text-danger shadow-sm">
            {errorText}
          </div>
        ) : null}

        {cacheDownloading && cacheProgress ? (
          <div className="rounded-lg border border-line bg-panel p-3 text-sm text-ink-muted shadow-sm">
            {cacheProgress.total > 0
              ? `正在缓存：${cacheProgress.done}/${cacheProgress.total}`
              : "正在准备缓存..."}
            {cacheProgress.failed ? ` · 失败 ${cacheProgress.failed}` : ""}
          </div>
        ) : null}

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
                      onClick={jumpToProgress}
                      disabled={!progress?.chapterId}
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

              <div className="rounded-lg border border-line bg-panel p-4 shadow-sm">
                <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
                  <div>
                    <div className="text-sm font-medium text-ink">
                      评论{commentTotal != null ? `（${commentTotal}）` : ""}
                    </div>
                    <div className="text-xs text-ink-subtle">第 {commentPage} 页</div>
                  </div>
                  <div className="flex items-center gap-2">
                    <button
                      type="button"
                      className="h-8 rounded-md border border-line bg-panel px-2 text-sm text-ink hover:bg-subtle"
                      onClick={() => setCommentPage((p) => Math.max(1, p - 1))}
                      disabled={commentLoading || commentPage <= 1}
                    >
                      上一页
                    </button>
                    <button
                      type="button"
                      className="h-8 rounded-md border border-line bg-panel px-2 text-sm text-ink hover:bg-subtle"
                      onClick={() => setCommentPage((p) => p + 1)}
                      disabled={commentLoading || !commentHasNext}
                    >
                      下一页
                    </button>
                    <button
                      type="button"
                      className="h-8 rounded-md border border-line bg-panel px-2 text-sm text-ink hover:bg-subtle"
                      onClick={() => void mutateComments()}
                      disabled={commentLoading}
                    >
                      刷新
                    </button>
                  </div>
                </div>

                <div className="mb-3 rounded-md border border-line bg-subtle p-3">
                  {commentReplyTo ? (
                    <div className="mb-2 flex items-center justify-between text-xs text-ink-subtle">
                      <span>回复 @ {commentUserName(commentReplyTo)}</span>
                      <button
                        type="button"
                        className="text-xs text-ink-subtle hover:text-ink-secondary"
                        onClick={() => setCommentReplyTo(null)}
                        disabled={commentBusy}
                      >
                        取消回复
                      </button>
                    </div>
                  ) : null}
                  <textarea
                    className="h-24 w-full resize-none rounded-md border border-line bg-panel p-2 text-sm text-ink placeholder:text-ink-faint"
                    placeholder="写下你的评论..."
                    value={commentInput}
                    onChange={(e) => setCommentInput(e.currentTarget.value)}
                    disabled={commentBusy}
                  />
                  <div className="mt-2 flex items-center justify-between gap-2">
                    <div className="text-xs text-ink-subtle">
                      {commentBusy ? "正在发送..." : "发表评论"}
                    </div>
                    <Button
                      className="h-8 rounded-md border border-line bg-panel px-3 text-sm text-ink hover:bg-subtle disabled:opacity-60"
                      disabled={commentBusy || !commentInput.trim()}
                      loading={commentBusy}
                      onClick={sendComment}
                    >
                      发送
                    </Button>
                  </div>
                  {commentActionError ? (
                    <div className="mt-2 text-xs text-danger">{commentActionError}</div>
                  ) : null}
                </div>

                {commentErrorText ? (
                  <div className="mb-3 rounded-md border border-line bg-panel p-2 text-sm text-danger">
                    {commentErrorText}
                  </div>
                ) : null}

                {commentLoading ? (
                  <Loading />
                ) : commentList.length ? (
                  <div className="flex flex-col gap-3">
                    {commentList.map((item, idx) => {
                      const cid = commentId(item) || `comment-${idx}`;
                      const avatar = commentAvatar(item);
                      const name = commentUserName(item);
                      const level = commentLevelText(item);
                      const time = toText((item as any)?.addtime);
                      const content = renderCommentContent((item as any)?.content) || "—";
                      const likes = toText((item as any)?.likes);
                      const replies = commentReplies(item);
                      return (
                        <div
                          key={`${cid}-${idx}`}
                          className="rounded-md border border-line bg-panel p-3"
                        >
                          <div className="flex items-start gap-3">
                            {avatar ? (
                              <img
                                src={avatar}
                                alt={name}
                                className="h-9 w-9 flex-none rounded-full border border-line object-cover"
                                loading="lazy"
                              />
                            ) : (
                              <div className="flex h-9 w-9 flex-none items-center justify-center rounded-full border border-line bg-subtle text-xs text-ink-faint">
                                用户
                              </div>
                            )}
                            <div className="min-w-0 flex-1">
                              <div className="flex flex-wrap items-center gap-2">
                                <span className="text-sm font-medium text-ink">{name}</span>
                                {level ? (
                                  <span className="text-xs text-ink-subtle">{level}</span>
                                ) : null}
                                {time ? (
                                  <span className="text-xs text-ink-faint">{time}</span>
                                ) : null}
                              </div>
                              <div className="mt-1 whitespace-pre-wrap text-sm text-ink-secondary">{content}</div>
                              <div className="mt-2 flex items-center gap-3 text-xs text-ink-subtle">
                                {likes ? <span>赞 {likes}</span> : null}
                                <button
                                  type="button"
                                  className="text-xs text-ink-subtle hover:text-ink-secondary"
                                  onClick={() => setCommentReplyTo(item)}
                                  disabled={commentBusy}
                                >
                                  回复
                                </button>
                              </div>
                            </div>
                          </div>

                          {replies.length ? (
                            <div className="mt-3 space-y-2 border-l-2 border-line-soft pl-3">
                              {replies.map((reply, ridx) => {
                                const rid = commentId(reply) || `reply-${ridx}`;
                                const rname = commentUserName(reply);
                                const rlevel = commentLevelText(reply);
                                const rtime = toText((reply as any)?.addtime);
                                const rcontent = renderCommentContent((reply as any)?.content) || "—";
                                const rlikes = toText((reply as any)?.likes);
                                return (
                                  <div key={`${rid}-${ridx}`} className="rounded-md bg-subtle p-2">
                                    <div className="flex flex-wrap items-center gap-2">
                                      <span className="text-xs font-medium text-ink">{rname}</span>
                                      {rlevel ? (
                                        <span className="text-[11px] text-ink-subtle">{rlevel}</span>
                                      ) : null}
                                      {rtime ? (
                                        <span className="text-[11px] text-ink-faint">{rtime}</span>
                                      ) : null}
                                    </div>
                                    <div className="mt-1 whitespace-pre-wrap text-xs text-ink-secondary">
                                      {rcontent}
                                    </div>
                                    <div className="mt-1 flex items-center gap-2 text-[11px] text-ink-subtle">
                                      {rlikes ? <span>赞 {rlikes}</span> : null}
                                      <button
                                        type="button"
                                        className="text-[11px] text-ink-subtle hover:text-ink-secondary"
                                        onClick={() => setCommentReplyTo(reply)}
                                        disabled={commentBusy}
                                      >
                                        回复
                                      </button>
                                    </div>
                                  </div>
                                );
                              })}
                            </div>
                          ) : null}
                        </div>
                      );
                    })}
                  </div>
                ) : (
                  <div className="text-sm text-ink-muted">暂无评论</div>
                )}
              </div>
            </div>
          </div>
        ) : null}
      </div>
    </div>
  );
}
