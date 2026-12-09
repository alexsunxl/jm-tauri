import { useCallback, useEffect, useRef, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { X } from "lucide-react";

import type { Session } from "../auth/session";
import { isAuthExpiredError } from "../auth/errors";
import CoverImage from "../components/CoverImage";
import ListViewToggle from "../components/ListViewToggle";
import { getImgBase } from "../config/endpoints";

type SearchSort = "mr" | "mv" | "mp" | "tf";
type SearchTarget = { query: string; sort: SearchSort; page: number; tagsOnly?: boolean };
type SearchResponse = { total?: number | string; content: any[] };
type SearchResult = { target: SearchTarget; data: SearchResponse; pageSize?: number; lastPage?: number };
type SearchRequest = { id: string; target: SearchTarget };
type SearchFeedback =
  | { kind: "loading"; target: SearchTarget; cancelledPage?: number }
  | { kind: "error"; target: SearchTarget; message: string }
  | { kind: "notice"; message: string };

function sameSearch(left: SearchTarget, right: SearchTarget) {
  return left.query === right.query && left.sort === right.sort && Boolean(left.tagsOnly) === Boolean(right.tagsOnly);
}

function samePage(left: SearchTarget, right: SearchTarget) {
  return sameSearch(left, right) && left.page === right.page;
}

function resultIds(items: SearchResponse["content"]) {
  const ids = items.map((item) => typeof item?.id === "string" || typeof item?.id === "number" ? String(item.id) : "");
  return ids.length && ids.every(Boolean) ? JSON.stringify(ids.sort()) : null;
}

function loadPrefs(): { sort: SearchSort } {
  try {
    const sort = (localStorage.getItem("jm_search_sort") as any) ?? "mr";
    return {
      sort: sort === "mv" || sort === "mp" || sort === "tf" ? sort : "mr",
    };
  } catch {
    return { sort: "mr" };
  }
}

function savePrefs(p: { sort: SearchSort }) {
  try {
    localStorage.setItem("jm_search_sort", p.sort);
  } catch {
    // ignore
  }
}

function loadHistory(): string[] {
  try {
    const raw = localStorage.getItem("jm_search_history");
    if (!raw) return [];
    const arr = JSON.parse(raw);
    return Array.isArray(arr) ? arr.filter((s) => typeof s === "string" && s.trim()) : [];
  } catch {
    return [];
  }
}

function saveHistory(list: string[]) {
  try {
    localStorage.setItem("jm_search_history", JSON.stringify(list.slice(0, 30)));
  } catch {
    // ignore
  }
}

export default function SearchPage(props: {
  session: Session;
  onAuthExpired: () => void;
  onOpenComic: (aid: string) => void;
}) {
  const [searchParams, setSearchParams] = useSearchParams();
  const [queryInput, setQueryInput] = useState("");
  const [searchSort, setSearchSort] = useState(() => loadPrefs().sort);
  const [result, setResult] = useState<SearchResult | null>(null);
  const [feedback, setFeedback] = useState<SearchFeedback | null>(null);
  const resultRef = useRef<SearchResult | null>(null);
  const pendingRef = useRef<SearchRequest | null>(null);
  const resultListRef = useRef<HTMLDivElement>(null);
  const restoredParamsRef = useRef<string | null>(null);
  const viewKey = "jm_view_search";
  const [viewMode, setViewMode] = useState<"list" | "card">(() => {
    try {
      const v = localStorage.getItem(viewKey);
      return v === "card" ? "card" : "list";
    } catch {
      return "list";
    }
  });
  const [historyOpen, setHistoryOpen] = useState(false);
  const [history, setHistory] = useState<string[]>(() => loadHistory());
  const [historyFilter, setHistoryFilter] = useState("");

  const composingRef = useRef(false);
  const queryInputRef = useRef<HTMLInputElement | null>(null);
  const dropdownRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    try {
      localStorage.setItem(viewKey, viewMode);
    } catch {
      // ignore
    }
  }, [viewMode, viewKey]);

  useEffect(() => {
    const onDown = (ev: MouseEvent) => {
      const t = ev.target as HTMLElement | null;
      if (!t) return;
      if (queryInputRef.current?.contains(t)) return;
      if (dropdownRef.current?.contains(t)) return;
      setHistoryOpen(false);
    };
    window.addEventListener("mousedown", onDown);
    return () => window.removeEventListener("mousedown", onDown);
  }, []);

  const cancelPending = useCallback(() => {
    const pending = pendingRef.current;
    pendingRef.current = null;
    if (pending) {
      void import("@tauri-apps/api/core")
        .then(({ invoke }) => invoke("api_search_cancel", { requestId: pending.id }))
        .catch(() => {});
    }
    return pending;
  }, []);

  useEffect(() => {
    return () => { cancelPending(); };
  }, [cancelPending]);

  const requestSearch = useCallback(async (target: SearchTarget, updateUrl = true) => {
    if (pendingRef.current && samePage(pendingRef.current.target, target)) return;
    const cancelled = cancelPending();
    const displayed = resultRef.current;
    if (displayed && samePage(displayed.target, target) && cancelled) {
      setFeedback({ kind: "notice", message: `已取消加载第 ${cancelled.target.page} 页，当前显示第 ${target.page} 页。` });
      return;
    }

    const id = Array.from(crypto.getRandomValues(new Uint32Array(4))).join("-");
    const request = { id, target };
    pendingRef.current = request;
    setFeedback({ kind: "loading", target, cancelledPage: cancelled?.target.page });
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      if (pendingRef.current !== request) return;
      const fetchPage = (page: number) => invoke<SearchResponse>("api_search", {
        requestId: request.id,
        searchQuery: target.query,
        sort: target.sort,
        page: String(page),
        tagsOnly: Boolean(target.tagsOnly),
        cookies: props.session.cookies,
      });
      let data = await fetchPage(target.page);
      if (pendingRef.current !== request) return;
      if (!Array.isArray(data?.content)) throw new Error("搜索响应缺少结果列表");

      const previous = displayed && sameSearch(displayed.target, target) ? displayed : null;
      const total = data.total == null || data.total === "" ? NaN : Number(data.total);
      let resolvedTarget = target;
      let confirmedLastPage: number | undefined;
      if (previous && target.page !== previous.target.page) {
        const reportedLastPage = previous.pageSize && Number.isSafeInteger(total) && total >= 0
          ? Math.max(1, Math.ceil(total / previous.pageSize))
          : undefined;
        const ids = resultIds(data.content);
        const repeats = ids != null && ids === resultIds(previous.data.content);
        const empty = !data.content.length;
        const repeatsLastPage = repeats && target.page === previous.target.page + 1 &&
          reportedLastPage === previous.target.page && total === Number(previous.data.total);
        if (empty && (target.page < previous.target.page || (reportedLastPage != null && target.page <= reportedLastPage))) {
          throw new Error("服务器没有返回这一页的结果");
        }
        if (repeats && !repeatsLastPage) {
          throw new Error("服务器返回了与当前页相同的结果");
        }
        if (empty || repeatsLastPage) {
          const lastPage = Math.max(previous.target.page, Math.min(reportedLastPage ?? Infinity, target.page - 1));
          resultRef.current = { ...previous, lastPage };
          setResult(resultRef.current);
          setFeedback({ kind: "notice", message: lastPage === previous.target.page
            ? "已到最后一页。"
            : `第 ${target.page} 页没有结果，仍显示第 ${previous.target.page} 页。` });
          return;
        }
        if (ids && reportedLastPage != null && reportedLastPage > previous.target.page && reportedLastPage < target.page) {
          const last = await fetchPage(reportedLastPage);
          if (pendingRef.current !== request) return;
          if (Number(last?.total) === total && Array.isArray(last.content) && resultIds(last.content) === ids) {
            resolvedTarget = { ...target, page: reportedLastPage };
            confirmedLastPage = reportedLastPage;
            data = last;
          }
        }
      }

      const pageSize = resolvedTarget.page === 1 ? data.content.length || undefined : previous?.pageSize;
      const lastPage = confirmedLastPage ?? (!data.content.length ? resolvedTarget.page
        : previous && resolvedTarget.page !== previous.target.page &&
          previous.lastPage != null && resolvedTarget.page <= previous.lastPage ? previous.lastPage : undefined);
      const nextResult = { target: resolvedTarget, data, pageSize, lastPage };
      resultRef.current = nextResult;
      setResult(nextResult);
      setFeedback(null);
      if (updateUrl || resolvedTarget !== target) {
        const params = new URLSearchParams({ q: resolvedTarget.query, sort: resolvedTarget.sort, page: String(resolvedTarget.page) });
        if (resolvedTarget.tagsOnly) params.set("mode", "tag");
        setSearchParams(params, { replace: true });
      }
      if (previous && resolvedTarget.page !== previous.target.page) {
        window.requestAnimationFrame(() => {
          if (resultRef.current === nextResult && !pendingRef.current) {
            resultListRef.current?.scrollIntoView({ block: "start" });
          }
        });
      }
    } catch (error) {
      if (pendingRef.current !== request) return;
      if (isAuthExpiredError(error)) {
        setFeedback(null);
        props.onAuthExpired();
      } else {
        setFeedback({ kind: "error", target, message: error instanceof Error ? error.message : String(error) });
      }
    } finally {
      if (pendingRef.current === request) pendingRef.current = null;
    }
  }, [cancelPending, props.onAuthExpired, props.session.cookies, setSearchParams]);

  const submitSearch = useCallback((query: string, sort: SearchSort) => {
    const q = query.trim();
    if (!q) return;
    const m = q.match(/^(?:jm|JM)?(\d+)$/);
    if (m) {
      cancelPending();
      props.onOpenComic(m[1]);
      return;
    }
    setHistoryOpen(false);
    setHistory((prev) => {
      const nextHistory = [q, ...prev.filter((x) => x !== q)].slice(0, 30);
      saveHistory(nextHistory);
      return nextHistory;
    });
    void requestSearch({ query: q, sort, page: 1 });
  }, [cancelPending, props.onOpenComic, requestSearch]);

  const paramsKey = searchParams.toString();

  useEffect(() => {
    let stale = false;
    queueMicrotask(() => {
      if (stale || restoredParamsRef.current === paramsKey) return;
      restoredParamsRef.current = paramsKey;
      const params = new URLSearchParams(paramsKey);
      const rawSort = params.get("sort");
      const sort = rawSort === "mv" || rawSort === "mp" || rawSort === "tf" || rawSort === "mr"
        ? rawSort
        : loadPrefs().sort;
      const rawPage = Number(params.get("page"));
      const routeTarget = {
        query: (params.get("q") ?? "").trim(),
        sort,
        page: Number.isSafeInteger(rawPage) && rawPage > 0 ? rawPage : 1,
        tagsOnly: params.get("mode") === "tag",
      };
      let prefill = "";
      try {
        prefill = (localStorage.getItem("jm_search_prefill") ?? "").trim();
        if (prefill) localStorage.removeItem("jm_search_prefill");
      } catch {}
      if (prefill) {
        setQueryInput(prefill);
        setSearchSort(sort);
        submitSearch(prefill, sort);
      } else if (!resultRef.current || !samePage(resultRef.current.target, routeTarget)) {
        setQueryInput(routeTarget.query);
        setSearchSort(sort);
        if (routeTarget.query) {
          void requestSearch(routeTarget, false);
        } else {
          cancelPending();
          resultRef.current = null;
          setResult(null);
          setFeedback(null);
        }
      }
    });
    return () => { stale = true; };
  }, [cancelPending, paramsKey, requestSearch, submitSearch]);

  const movePage = (step: number) => {
    const displayed = resultRef.current;
    const target = pendingRef.current?.target ?? displayed?.target;
    if (!target) return;
    const page = target.page + step;
    const lastPage = displayed && sameSearch(displayed.target, target) ? displayed.lastPage : undefined;
    if (page < 1 || (lastPage != null && page > lastPage)) return;
    void requestSearch({ ...target, page });
  };

  const pageTarget = feedback?.kind === "loading" ? feedback.target : result?.target;
  const lastPage = result && pageTarget && sameSearch(result.target, pageTarget) ? result.lastPage : undefined;
  const list = result?.data.content ?? [];
  const atLastPage = Boolean(list.length && lastPage != null && pageTarget?.page === lastPage);
  const showEmpty = !list.length && feedback?.kind !== "loading" && feedback?.kind !== "error";

  return (
    <div className="flex flex-col gap-3">
      <div className="rounded-lg border border-line bg-panel p-3 text-sm text-ink-muted shadow-sm">
        {(result ? result.target.tagsOnly : pageTarget?.tagsOnly) ? "标签搜索" : "搜索"} ·{" "}
        {result ? `${result.data.total != null ? `共 ${String(result.data.total)} 条 · ` : ""}第 ${result.target.page} 页` : "—"}
      </div>

      <div className="rounded-lg border border-line bg-panel p-4 shadow-sm">
        <div className="mb-3 text-sm font-medium text-ink">条件</div>
        <div className="flex flex-wrap items-center gap-2">
          <div className="relative min-w-0 flex-1">
            <input
              ref={queryInputRef}
              className="h-9 w-full rounded-md border border-line bg-panel px-3 text-sm"
              placeholder="输入关键词 / JM12345"
              value={queryInput}
              onFocus={() => {
                setHistory(loadHistory());
                setHistoryFilter(queryInput);
                setHistoryOpen(true);
              }}
              onClick={() => {
                setHistory(loadHistory());
                setHistoryFilter(queryInput);
                setHistoryOpen(true);
              }}
              onChange={(e) => {
                const next = e.currentTarget.value;
                setQueryInput(next);
                setHistoryFilter(next);
              }}
              onCompositionStart={() => {
                composingRef.current = true;
              }}
              onCompositionEnd={(e) => {
                composingRef.current = false;
                const next = e.currentTarget.value;
                setQueryInput(next);
                setHistoryFilter(next);
              }}
              onBlur={() => {
                // Some Windows IME paths may miss compositionend on blur.
                composingRef.current = false;
              }}
              onKeyDown={(e) => {
                const native = e.nativeEvent as KeyboardEvent;
                if (e.key === "Enter" && !composingRef.current && !native.isComposing) {
                  submitSearch(queryInput, searchSort);
                }
              }}
            />
            {historyOpen ? (
              <div
                ref={dropdownRef}
                className="absolute left-0 right-0 top-10 z-20 max-h-[280px] overflow-auto rounded-md border border-line bg-panel shadow-sm"
              >
                <div className="flex items-center justify-between border-b border-line-soft px-3 py-2 text-xs text-ink-muted">
                  <div>搜索记录</div>
                </div>
                <div className="p-1">
                  {(() => {
                    const needle = historyFilter.trim().toLowerCase();
                    const items = needle
                      ? history.filter((h) => h.toLowerCase().includes(needle))
                      : history;
                    if (!items.length) {
                      return <div className="px-3 py-2 text-sm text-ink-subtle">暂无记录</div>;
                    }
                    return (
                      <div className="flex flex-wrap gap-2 p-2">
                        {items.map((h) => (
                          <button
                            key={h}
                            type="button"
                            className="group flex max-w-full items-center gap-1 rounded-full border border-line bg-panel px-2 py-1 text-left text-sm text-ink hover:bg-subtle"
                            onClick={() => {
                              setQueryInput(h);
                              setHistoryOpen(false);
                              submitSearch(h, searchSort);
                            }}
                            title={h}
                          >
                            <span className="block max-w-[200px] truncate">{h}</span>
                            <span className="ml-1 inline-flex h-5 w-5 flex-none items-center justify-center rounded-full text-ink-faint hover:bg-canvas hover:text-ink-secondary">
                              <button
                                type="button"
                                className="flex h-5 w-5 items-center justify-center"
                                aria-label={`删除搜索记录 ${h}`}
                                onClick={(e) => {
                                  e.stopPropagation();
                                  setHistory((prev) => {
                                    const next = prev.filter((x) => x !== h);
                                    saveHistory(next);
                                    return next;
                                  });
                                }}
                              >
                                <X className="h-3.5 w-3.5" />
                              </button>
                            </span>
                          </button>
                        ))}
                      </div>
                    );
                  })()}
                </div>
              </div>
            ) : null}
          </div>
          <select
            className="h-9 rounded-md border border-line bg-panel px-2 text-sm"
            value={searchSort}
            onChange={(e) => {
              const next = e.currentTarget.value as SearchSort;
              const target = pendingRef.current?.target ?? (feedback?.kind === "error" ? feedback.target : resultRef.current?.target);
              setSearchSort(next);
              savePrefs({ sort: next });
              if (target) {
                void requestSearch({ ...target, sort: next, page: 1 });
              }
            }}
          >
            <option value="mr">最新</option>
            <option value="mv">最多点击</option>
            <option value="mp">最多图片</option>
            <option value="tf">最多爱心</option>
          </select>
          <button
            type="button"
            className="h-9 rounded-md border border-line bg-panel px-3 text-sm hover:bg-subtle disabled:opacity-60"
            onClick={() => submitSearch(queryInput, searchSort)}
          >
            搜索
          </button>
        </div>

        <div className="mt-3 flex flex-wrap items-center gap-2">
          <button
            type="button"
            className="h-9 rounded-md border border-line bg-panel px-3 text-sm hover:bg-subtle disabled:opacity-60"
            onClick={() => movePage(-1)}
            disabled={!pageTarget || pageTarget.page <= 1}
          >
            上一页
          </button>
          <button
            type="button"
            className="h-9 rounded-md border border-line bg-panel px-3 text-sm hover:bg-subtle disabled:opacity-60"
            onClick={() => movePage(1)}
            disabled={!pageTarget || (lastPage != null && pageTarget.page >= lastPage)}
          >
            下一页
          </button>
          <div role="status" className="text-sm text-ink-muted">
            {feedback?.kind === "loading" ? (
              `${feedback.cancelledPage == null ? "" : `已取消加载第 ${feedback.cancelledPage} 页，`}正在加载第 ${feedback.target.page} 页…`
            ) : feedback?.kind === "notice" ? feedback.message : !feedback && atLastPage ? "已到最后一页。" : null}
          </div>
        </div>

        {feedback?.kind === "error" ? (
          <div className="mt-3 rounded-md border border-line bg-panel p-2 text-sm text-danger">
            <p role="alert">第 {feedback.target.page} 页加载失败：{feedback.message}</p>
            <button
              type="button"
              className="mt-2 rounded-md border border-danger-line px-2 py-1 hover:bg-danger-soft"
              onClick={() => void requestSearch(feedback.target)}
            >
              重试第 {feedback.target.page} 页
            </button>
          </div>
        ) : null}
      </div>

      <div ref={resultListRef} className="rounded-lg border border-line bg-panel p-4 shadow-sm">
        <div className="mb-3 flex items-center justify-between gap-2 text-sm font-medium text-ink">
          <div>结果</div>
          <ListViewToggle value={viewMode} onChange={setViewMode} />
        </div>
        {viewMode === "card" ? (
          <div className="mt-3">
            {showEmpty ? (
              <div className="rounded-md border border-dashed border-line p-3 text-center text-sm text-ink-subtle">
                暂无结果
              </div>
            ) : null}
            <div className="grid grid-cols-2 gap-3 md:grid-cols-3">
              {list.map((item, idx) => {
                const aid =
                  typeof item?.id === "string" || typeof item?.id === "number" ? String(item.id) : "";
                const title =
                  typeof item?.name === "string"
                    ? item.name
                    : typeof item?.title === "string"
                      ? item.title
                      : `搜索结果 ${idx + 1}`;
                const author =
                  typeof item?.author === "string"
                    ? item.author
                    : Array.isArray(item?.author)
                      ? item.author.join(", ")
                      : "";
                const cover = aid ? `${getImgBase()}/media/albums/${aid}_3x4.jpg` : "";
                return (
                  <div
                    key={`${aid}-${idx}`}
                    className="flex flex-col overflow-hidden rounded-md border border-line bg-panel"
                  >
                    <button
                      type="button"
                      className="relative aspect-[3/4] w-full overflow-hidden bg-canvas"
                      onClick={() => aid && props.onOpenComic(aid)}
                      disabled={!aid}
                    >
                      <CoverImage src={cover} alt={title} className="h-full w-full object-cover" />
                    </button>
                    <div className="flex flex-1 flex-col gap-1 p-2">
                      <button
                        type="button"
                        className="line-clamp-2 text-left text-sm font-medium text-ink hover:underline"
                        onClick={() => aid && props.onOpenComic(aid)}
                        disabled={!aid}
                      >
                        {title}
                      </button>
                      <div className="truncate text-xs text-ink-muted">
                        {author ? `作者：${author}` : "作者：—"}
                      </div>
                      <div className="truncate text-xs text-ink-subtle">AID：{aid || "—"}</div>
                    </div>
                  </div>
                );
              })}
            </div>
          </div>
        ) : (
          <div className="flex flex-col gap-2">
            {list.map((item, idx) => {
              const aid =
                typeof item?.id === "string" || typeof item?.id === "number" ? String(item.id) : "";
              const title =
                typeof item?.name === "string"
                  ? item.name
                  : typeof item?.title === "string"
                    ? item.title
                    : `搜索结果 ${idx + 1}`;
              const author =
                typeof item?.author === "string"
                  ? item.author
                  : Array.isArray(item?.author)
                    ? item.author.join(", ")
                    : "";
              const categoryMain =
                typeof item?.category?.title === "string" ? item.category.title : "";
              const categorySub =
                typeof item?.category_sub?.title === "string" ? item.category_sub.title : "";
              const category =
                categoryMain && categorySub ? `${categoryMain}/${categorySub}` : categoryMain || categorySub;
              const cover = aid ? `${getImgBase()}/media/albums/${aid}_3x4.jpg` : "";

              return (
                <div
                  key={`${aid}-${idx}`}
                  className="flex items-center justify-between gap-3 rounded-md border border-line bg-panel px-3 py-2"
                >
                  <div className="flex min-w-0 items-center gap-3">
                    <div className="h-16 w-12 flex-none overflow-hidden rounded bg-canvas">
                      <CoverImage src={cover} alt={title} className="h-full w-full object-cover" />
                    </div>
                    <div className="min-w-0">
                      <button
                        type="button"
                        className="line-clamp-2 text-left text-sm font-medium text-ink hover:underline"
                        onClick={() => aid && props.onOpenComic(aid)}
                        disabled={!aid}
                      >
                        {title}
                      </button>
                      <div className="mt-1 text-xs text-ink-muted">
                        {author ? `作者：${author} · ` : ""}
                        {category ? `分类：${category} · ` : ""}
                        AID：{aid || "—"}
                      </div>
                    </div>
                  </div>
                  <button
                    type="button"
                    className="h-8 flex-none rounded-md border border-line bg-panel px-2 text-sm text-ink hover:bg-subtle disabled:opacity-60"
                    onClick={() => aid && props.onOpenComic(aid)}
                    disabled={!aid}
                  >
                    详情
                  </button>
                </div>
              );
            })}
            {showEmpty ? <div className="text-sm text-ink-muted">暂无结果</div> : null}
          </div>
        )}
      </div>
    </div>
  );
}
