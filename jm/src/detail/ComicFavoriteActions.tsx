import { useCallback, useState } from "react";
import { Bookmark, Heart } from "lucide-react";
import type { Session } from "../auth/session";
import { isAuthExpiredError } from "../auth/errors";
import { useToast } from "../components/Toast";
import type { Album } from "../reading/album";
import { DetailHeaderAction } from "./DetailHeaderAction";
import { useLocalFavorite } from "../favorites/useLocalFavorite";

export function ComicFavoriteActions(props: {
  album: Album | null;
  rootAid: string;
  author: string;
  coverUrl: string;
  session: Session;
  onAuthExpired: () => void;
  refreshAlbum: () => Promise<unknown>;
}) {
  const { album, rootAid, author, coverUrl, refreshAlbum } = props;
  const { localFavBusy, isLocalFav, toggleLocalFavorite } = useLocalFavorite({
    aid: rootAid,
    title: album?.name ?? "",
    author,
    coverUrl,
  });
  const { showToast } = useToast();
  const [toggleBusy, setToggleBusy] = useState(false);
  const toggleFavorite = useCallback(async () => {
    if (!album) return;
    const wasFavorite = Boolean(album.is_favorite);
    setToggleBusy(true);
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      await invoke("api_favorite_toggle", { aid: rootAid, cookies: props.session.cookies });
      await refreshAlbum();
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
  }, [album, refreshAlbum, props.onAuthExpired, props.session.cookies, rootAid, showToast]);

  return (
    <>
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
    </>
  );
}
