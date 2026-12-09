import { useRef, useState } from "react";
import useSWR from "swr";
import { isAuthExpiredError } from "../auth/errors";
import type { Session } from "../auth/session";
import { useToast } from "../components/Toast";

type OnlineFavoriteTag = { tag: string; updatedAt?: string | null };

export function hasOnlineSession(session: Session) {
  return Boolean(session.cookies && Object.keys(session.cookies).length);
}

export function onlineTagError(error: unknown) {
  return isAuthExpiredError(error) ? "登录会话不可用，请重新登录后重试"
    : error instanceof Error ? error.message : String(error);
}

export function useOnlineFavoriteTags(session: Session, enabled = true) {
  const { showToast } = useToast();
  const signedIn = hasOnlineSession(session);
  const pending = useRef(new Set<string>());
  const [pendingTags, setPendingTags] = useState<Set<string>>(() => new Set());
  const { data, error, isLoading, isValidating, mutate } = useSWR(
    enabled && signedIn ? ["online-favorite-tags", String(session.user.uid), session.cookies] as const : null,
    async ([, , cookies]) => {
      const { invoke } = await import("@tauri-apps/api/core");
      return invoke<OnlineFavoriteTag[]>("api_online_favorite_tags", { cookies });
    },
    { shouldRetryOnError: false },
  );

  const setFavorite = async (tag: string, favorite: boolean) => {
    if (!signedIn || !data || pending.current.has(tag)) return;
    pending.current.add(tag);
    setPendingTags(new Set(pending.current));
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("api_online_favorite_tag_set", { tag, favorite, cookies: session.cookies });
      await mutate((entries) => {
        const rest = (entries ?? []).filter((entry) => entry.tag !== tag);
        return favorite ? [{ tag }, ...rest] : rest;
      }, { revalidate: false });
      showToast({ ok: true, text: favorite ? "已收藏标签" : "已取消收藏标签" });
    } catch (error) {
      showToast({ ok: false, text: `标签收藏操作失败：${onlineTagError(error)}` });
    } finally {
      pending.current.delete(tag);
      setPendingTags(new Set(pending.current));
    }
  };

  return { signedIn, tags: data, error, isLoading, isValidating, refresh: mutate, pendingTags, setFavorite };
}
