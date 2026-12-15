import { useCallback, useEffect, useMemo, useState } from "react";
import useSWR from "swr";
import type { Session } from "../auth/session";
import { isAuthExpiredError } from "../auth/errors";
import Button from "../components/Button";
import { useToast } from "../components/Toast";
import Loading from "../components/Loading";
import { toText } from "./displayText";
import type { CommentItem } from "./commentContent";
import {
  commentId,
  commentUserName,
  commentAvatar,
  commentLevelText,
  commentReplies,
  renderCommentContent,
} from "./commentContent";

type CommentPage = {
  list?: CommentItem[];
  total?: unknown;
  count?: unknown;
  total_num?: unknown;
  page_count?: unknown;
  pageCount?: unknown;
  pages?: unknown;
};

export function ComicComments(props: {
  rootAid: string;
  session: Session;
  usingOfflineAlbum: boolean;
  onAuthExpired: () => void;
  refreshAlbum: () => Promise<unknown>;
}) {
  const { rootAid, usingOfflineAlbum, refreshAlbum } = props;
  const [commentPage, setCommentPage] = useState(1);
  const [commentInput, setCommentInput] = useState("");
  const [commentReplyTo, setCommentReplyTo] = useState<CommentItem | null>(null);
  const [commentBusy, setCommentBusy] = useState(false);
  const [commentActionError, setCommentActionError] = useState("");
  const [commentPageSize, setCommentPageSize] = useState(0);
  const { showToast } = useToast();
  const {
    data: commentData,
    error: commentError,
    isValidating: commentValidating,
    mutate: mutateComments,
  } = useSWR(
    rootAid && !usingOfflineAlbum ? ["comments", rootAid, commentPage, props.session.cookies] : null,
    async ([, aid, page, cookies]) => {
      const { invoke } = await import("@tauri-apps/api/core");
      return invoke<CommentPage>("api_comments", {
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
      await Promise.all([mutateComments(), refreshAlbum()]);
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
    refreshAlbum,
    mutateComments,
    props.onAuthExpired,
    props.session.cookies,
    rootAid,
    showToast,
  ]);

  return (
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
            const time = toText(item?.addtime);
            const content = renderCommentContent(item?.content) || "—";
            const likes = toText(item?.likes);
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
                      const rtime = toText(reply?.addtime);
                      const rcontent = renderCommentContent(reply?.content) || "—";
                      const rlikes = toText(reply?.likes);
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
  );
}
