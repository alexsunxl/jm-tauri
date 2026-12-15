import { useCallback, useEffect, useState } from "react";
import { useToast } from "../components/Toast";

export function useLocalFavorite({ aid, title, author, coverUrl, addedMessage = "已添加到本地收藏" }: {
  aid: string;
  title: string;
  author: string;
  coverUrl: string;
  addedMessage?: string;
}) {
  const { showToast } = useToast();
  const [localFavBusy, setLocalFavBusy] = useState(false);
  const [isLocalFav, setIsLocalFav] = useState(false);
  useEffect(() => {
    let cancelled = false;
    const run = async () => {
      try {
        const { invoke } = await import("@tauri-apps/api/core");
        const ok = await invoke<boolean>("api_local_favorite_has", { aid });
        if (!cancelled) setIsLocalFav(Boolean(ok));
      } catch {
        if (!cancelled) setIsLocalFav(false);
      }
    };
    void run();
    return () => {
      cancelled = true;
    };
  }, [aid]);

  const toggleLocalFavorite = useCallback(async () => {
    setLocalFavBusy(true);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const nowFav = await invoke<boolean>("api_local_favorite_toggle", {
        aid,
        title,
        author,
        coverUrl,
      });
      setIsLocalFav(Boolean(nowFav));
      showToast({
        ok: true,
        text: nowFav ? addedMessage : "已取消本地收藏",
      });
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e);
      showToast({ ok: false, text: `本地收藏失败：${msg}` });
    } finally {
      setLocalFavBusy(false);
    }
  }, [aid, title, author, coverUrl, addedMessage, showToast]);

  return { isLocalFav, localFavBusy, toggleLocalFavorite };
}
