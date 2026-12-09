import { Star } from "lucide-react";
import type { Session } from "../auth/session";
import { onlineTagError, useOnlineFavoriteTags } from "./onlineTags";

export default function OnlineTagList(props: { session: Session; onOpenTag: (tag: string) => void }) {
  const { signedIn, tags, error, isLoading, isValidating, refresh, pendingTags, setFavorite } = useOnlineFavoriteTags(props.session);
  return (
    <div className="rounded-lg border border-line bg-panel p-4 shadow-sm">
      <div className="mb-3 flex items-center justify-between gap-2">
        <h2 className="text-sm font-medium text-ink">收藏的标签</h2>
        {signedIn ? (
          <button type="button" className="rounded-md border border-line px-2 py-1 text-xs text-ink hover:bg-subtle disabled:opacity-60"
            onClick={() => void refresh()} disabled={isValidating}>
            {isValidating ? "正在同步…" : "刷新标签"}
          </button>
        ) : null}
      </div>
      {!signedIn ? <p className="text-sm text-ink-muted">登录账号后可查看收藏的标签。</p> : null}
      {error ? <p role="alert" className="mb-2 text-sm text-danger">同步标签失败：{onlineTagError(error)}</p> : null}
      {isLoading ? <p role="status" className="text-sm text-ink-muted">正在加载收藏标签…</p> : null}
      {tags?.length === 0 && !error ? <p className="text-sm text-ink-muted">还没有收藏标签，可在漫画详情页收藏。</p> : null}
      {tags?.length ? (
        <ul className="flex flex-wrap gap-2">
          {tags.map(({ tag }) => (
            <li key={tag} className="inline-flex max-w-full items-center rounded-full border border-line bg-subtle">
              <button type="button" className="min-w-0 truncate px-3 py-1.5 text-sm text-ink hover:underline"
                onClick={() => props.onOpenTag(tag)}>{tag}</button>
              <button type="button" aria-label={`取消收藏标签 ${tag}`} title="取消收藏标签"
                className="flex shrink-0 rounded-full p-2 text-warning hover:bg-pressed disabled:opacity-60"
                disabled={pendingTags.has(tag)} onClick={() => void setFavorite(tag, false)}>
                <Star className="h-3.5 w-3.5 fill-current" aria-hidden="true" />
              </button>
            </li>
          ))}
        </ul>
      ) : null}
    </div>
  );
}
