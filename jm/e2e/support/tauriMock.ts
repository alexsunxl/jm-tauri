import type { Page } from "@playwright/test";

type MockFavorite = {
  aid: string;
  title: string;
  author: string;
  coverUrl: string;
  addedAt: number;
  updatedAt: number;
  latestChapterSort?: string | null;
  tags?: string[] | null;
};

type MockSearchItem = {
  id: string;
  name: string;
  author: string;
};

type MockHistoryItem = {
  id: string;
  name: string;
  author?: string;
};

type MockLatestItem = Record<string, unknown>;

type MockAlbumChapter = {
  id: string;
  sort?: string | number;
  name?: string;
  images?: string[];
};

type MockDomainCheck = {
  base: string;
  kind: "latest" | "reading";
  status: "ok" | "emptyImages" | "timeout";
  ms: number;
  httpStatus: number | null;
};

type MockOptions = {
  favorites?: MockFavorite[];
  onlineFavorites?: Array<{ id: string; name: string }>;
  searchItems?: MockSearchItem[];
  onlineFavoriteTags?: string[];
  failFirstOnlineTagUpdate?: boolean;
  latestItems?: MockLatestItem[];
  promoteBlocks?: unknown[];
  albumId?: string;
  albumTitle?: string;
  albumSeriesId?: string;
  albumSeries?: MockAlbumChapter[];
  albumTotalPhotos?: number | string;
  commentPages?: Array<Array<Record<string, unknown>>>;
  chapterImages?: Record<string, string[]>;
  offlineChapterImages?: Record<string, string[]>;
  offlineAlbum?: { id: string; series_id: string; name: string; series: MockAlbumChapter[] };
  albumError?: string;
  cacheItems?: Array<{ aid: string; title?: string; bytes: number; files: number }>;
  cachedComicPageCounts?: Record<string, number>;
  comicPageCountDelayMs?: number;
  followAids?: string[];
  readProgress?: Record<string, { updatedAt: number; chapterId?: string; pageIndex?: number }>;
  appVersion?: string;
  updateCheckInfo?: {
    currentVersion?: string;
    currentTag?: string | null;
    latestTag?: string | null;
    releaseUrl?: string | null;
    notes?: string | null;
    hasUpdate?: boolean;
    asset?: {
      name: string;
      url: string;
      size: number;
    } | null;
    isDev?: boolean;
    compareMode?: string | null;
  };
  updateDownloadPath?: string;
  domainChecks?: MockDomainCheck[];
  scanDelayMs?: number;
  latestDelayMs?: number;
  continuousReading?: boolean;
  blockedReaderChapters?: string[];
  blockCachePreparation?: boolean;
  blockedDetailRequests?: Array<"api_album" | "api_favorite_toggle" | "api_local_favorite_toggle">;
  readerImageDelayMs?: number;
  readerNetworkBytesPerSecond?: number;
  readerImageTransfers?: Record<string, { bytesPerSecond: number; totalBytes?: number }>;
  albumTags?: Record<string, unknown>;
  cachedFavoriteTags?: Record<string, string[]>;
  blockedTagAids?: string[];
  failedTagAids?: string[];
  noSession?: boolean;
  guest?: boolean;
  historyItems?: MockHistoryItem[];
  historyTotal?: number;
  historyError?: string;
};

export async function installTauriMock(page: Page, options: MockOptions = {}) {
  await page.addInitScript((payload: MockOptions) => {
    const favorites = Array.isArray(payload.favorites) ? payload.favorites : [];
    const searchItems = Array.isArray(payload.searchItems) ? payload.searchItems : [];
    const onlineFavoriteTags = new Set(payload.onlineFavoriteTags ?? []);
    const onlineFavoriteAlbums = new Set<string>();
    let failOnlineTagUpdate = payload.failFirstOnlineTagUpdate === true;
    const latestItems = Array.isArray(payload.latestItems) ? payload.latestItems : [];
    const promoteBlocks = Array.isArray(payload.promoteBlocks) ? payload.promoteBlocks : [];
    const albumSeries = Array.isArray(payload.albumSeries) ? payload.albumSeries : [];
    const chapterImages = payload.chapterImages ?? {};
    let cacheItems = payload.cacheItems ?? [];
    const cacheOverview = () => ({
      totalBytes: cacheItems.reduce((total, item) => total + item.bytes, 0),
      totalFiles: cacheItems.reduce((total, item) => total + item.files, 0),
      totalComics: cacheItems.length,
      updatedAt: Date.now(),
      items: [...cacheItems],
    });
    const followAids = Array.isArray(payload.followAids) ? payload.followAids : [];
    const readProgress = payload.readProgress ?? {};
    const appVersion =
      typeof payload.appVersion === "string" && payload.appVersion.trim()
        ? payload.appVersion.trim()
        : "0.1.25+dev";
    const scanDelayMs =
      typeof payload.scanDelayMs === "number" && Number.isFinite(payload.scanDelayMs)
        ? Math.max(0, payload.scanDelayMs)
        : 30;
    const latestDelayMs =
      typeof payload.latestDelayMs === "number" && Number.isFinite(payload.latestDelayMs)
        ? Math.max(0, payload.latestDelayMs)
        : 0;
    const updateDownloadPath =
      typeof payload.updateDownloadPath === "string" && payload.updateDownloadPath.trim()
        ? payload.updateDownloadPath.trim()
        : "/tmp/mock-update.bin";

    const defaultSession = {
      user: {
        uid: "10001",
        username: "e2e-user",
        level_name: "LV1",
        level: 1,
        coin: 100,
        favorites: 0,
        can_favorites: 0,
      },
      cookies: {
        AVS: "e2e",
      },
      savedAt: Date.now(),
    };
    const guestSession = {
      user: {
        uid: "guest",
        username: "游客",
        level_name: "",
        level: 0,
        coin: 0,
        favorites: 0,
        can_favorites: 0,
      },
      cookies: {},
      savedAt: Date.now(),
    };
    const historyItems = Array.isArray(payload.historyItems) ? payload.historyItems : [];
    const historyTotal =
      typeof payload.historyTotal === "number" ? payload.historyTotal : historyItems.length;
    const historyError = typeof payload.historyError === "string" ? payload.historyError : "";
    const fallbackCoverDataUrl =
      "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==";

    if (payload.guest) {
      localStorage.setItem("jm_session_v1", JSON.stringify(guestSession));
    } else if (!payload.noSession) {
      localStorage.setItem("jm_session_v1", JSON.stringify(defaultSession));
    }
    localStorage.setItem("jm_auto_login", "0");
    localStorage.setItem("jm_auto_sign", "0");
    localStorage.setItem("jm_save_password", "0");
    localStorage.setItem("jm_read_progress_v1", JSON.stringify(readProgress));
    localStorage.setItem("jm_continuous_reading", payload.continuousReading ? "1" : "0");

    let callbackId = 1;
    let eventListenerId = 1;
    const callbacks = new Map<number, (payload: unknown) => void>();
    const eventListeners = new Map<number, { event: string; handler: number }>();
    const cancelledScanIds = new Set<string>();

    (window as any).__mockInvokeCalls = [];
    (window as any).__mockAddOnlineFavoriteTag = (tag: string) => onlineFavoriteTags.add(tag);
    const tagCache: Record<string, string[]> = {
      ...(payload.cachedFavoriteTags ?? {}),
      ...JSON.parse(localStorage.getItem("jm_mock_favorite_tags") ?? "{}"),
    };
    (window as any).__mockActiveTagRequests = 0;
    (window as any).__mockPeakTagRequests = 0;
    (window as any).__mockFailedTagAids = new Set(payload.failedTagAids ?? []);
    (window as any).__mockAlbumTags = { ...(payload.albumTags ?? {}) };
    const tagReleases = new Map<string, () => void>();
    const tagGates = new Map((payload.blockedTagAids ?? []).map((id) => [
      id, new Promise<void>((resolve) => tagReleases.set(id, resolve)),
    ]));
    (window as any).__mockReleaseTagFetch = (id: string) => tagReleases.get(id)?.();
    (window as any).__mockActiveReaderRequests = 0;
    (window as any).__mockPeakReaderRequests = 0;
    (window as any).__mockReaderBytesPerSecond = payload.readerNetworkBytesPerSecond ?? 0;
    const readerImageReleases = new Map<string, () => void>();
    const readerImageGates = new Map(
      (payload.blockedReaderChapters ?? []).map((id) => [
        id,
        new Promise<void>((resolve) => readerImageReleases.set(id, resolve)),
      ]),
    );
    (window as any).__mockReleaseChapterImages = (id: string) => readerImageReleases.get(id)?.();
    const detailReleases = new Map<string, () => void>();
    const detailGates = new Map<string, Promise<void>>((payload.blockedDetailRequests ?? []).map((cmd) => [
      cmd, new Promise<void>((resolve) => detailReleases.set(cmd, resolve)),
    ]));
    const cachePreparationCancels = new Map<string, Array<() => void>>();
    (window as any).__mockReleaseDetailRequest = (cmd: string) => detailReleases.get(cmd)?.();
    (window as any).__mockSetChapterImages = (id: string, images: string[]) => {
      chapterImages[id] = images;
    };
    (window as any).isTauri = true;

    (window as any).__TAURI_EVENT_PLUGIN_INTERNALS__ = {
      unregisterListener: () => {
        // no-op for test mock
      },
    };

    const filterFavorites = (kind?: string) => {
      if (kind === "single") {
        return favorites.filter((it) => !it.latestChapterSort);
      }
      if (kind === "multi") {
        return favorites.filter((it) => Boolean(it.latestChapterSort));
      }
      return favorites;
    };

    const sleep = (ms: number) => new Promise<void>((resolve) => window.setTimeout(resolve, ms));

    const defaultUpdateCheckInfo = {
      currentVersion: appVersion,
      currentTag: null,
      latestTag: null,
      releaseUrl: "https://github.com/alexsunxl/jm-tauri/releases/latest",
      notes: null,
      hasUpdate: false,
      asset: null,
      isDev: !appVersion.includes("+jm-"),
      compareMode: "tag",
    };

    const updateCheckInfo = {
      ...defaultUpdateCheckInfo,
      ...(payload.updateCheckInfo ?? {}),
    };

    const emitEvent = (event: string, payload: unknown) => {
      for (const [id, listener] of eventListeners.entries()) {
        if (listener.event !== event) continue;
        const cb = callbacks.get(listener.handler);
        if (!cb) continue;
        cb({
          event,
          id,
          payload,
        });
      }
    };

    const domainBases = ["https://a.example.com", "https://b.example.com"];
    const domainChecks: Array<MockDomainCheck & { checkedAt: number }> = [];
    let lastReading: { base: string; fallbackFrom: string | null } | null = null;
    let finishDomainChecks: (() => void) | undefined;
    (window as any).__mockFinishDomainChecks = () => finishDomainChecks?.();
    (window as any).__mockReadingDomain = (base: string, fallbackFrom: string | null) => {
      lastReading = { base, fallbackFrom };
      emitEvent("api-domain-state-changed", null);
    };

    const invoke = async (cmd: string, args?: Record<string, unknown>): Promise<unknown> => {
      (window as any).__mockInvokeCalls.push({ cmd, args: args ?? {} });
      const detailGate = detailGates.get(cmd);
      if (detailGate) await detailGate;
      const readKey = typeof args?.readKey === "string" ? args.readKey : "";
      if (payload.blockCachePreparation && readKey.startsWith("cache:") &&
        (cmd === "api_chapter" || cmd === "api_chapter_scramble_id")) {
        return new Promise<never>((_, reject) => {
          const callbacks = cachePreparationCancels.get(readKey) ?? [];
          callbacks.push(() => reject("cancelled"));
          cachePreparationCancels.set(readKey, callbacks);
        });
      }
      switch (cmd) {
        case "login": {
          const username = typeof args?.username === "string" ? args.username.trim() : "";
          const password = typeof args?.password === "string" ? args.password : "";
          if (!username || !password) {
            throw new Error("请输入用户名和密码");
          }
          return { user: { ...defaultSession.user }, cookies: { AVS: "e2e" } };
        }
        case "api_history": {
          if (historyError) throw new Error(historyError);
          return { list: historyItems, total: historyTotal };
        }
        case "api_latest": {
          if (latestDelayMs) await sleep(latestDelayMs);
          return {
            total: latestItems.length,
            content: latestItems,
          };
        }
        case "api_promote": {
          return promoteBlocks;
        }
        case "api_search": {
          return {
            total: searchItems.length,
            content: searchItems,
          };
        }
        case "api_favorites": {
          const list = payload.onlineFavorites ?? [];
          return { list, total: list.length, folder_list: [] };
        }
        case "api_online_favorite_tags": {
          return Array.from(onlineFavoriteTags, (tag) => ({ tag, updatedAt: "刚刚" }));
        }
        case "api_online_favorite_tag_set": {
          if (failOnlineTagUpdate) {
            failOnlineTagUpdate = false;
            throw new Error("同步超时");
          }
          const tag = String(args?.tag);
          if (args?.favorite === true) onlineFavoriteTags.add(tag);
          else onlineFavoriteTags.delete(tag);
          return null;
        }
        case "api_cover_cache": {
          return "/tmp/mock-cover.jpg";
        }
        case "api_local_favorites_list": {
          const kind = typeof args?.kind === "string" ? args.kind : "all";
          const list = filterFavorites(kind);
          return {
            total: favorites.length,
            filtered: list.length,
            list: list.map((item) => ({ ...item, tags: tagCache[item.aid] ?? item.tags ?? null })),
          };
        }
        case "api_local_favorite_tags": {
          const aid = String(args?.aid);
          if (tagCache[aid]) return tagCache[aid];
          (window as any).__mockActiveTagRequests += 1;
          (window as any).__mockPeakTagRequests = Math.max(
            (window as any).__mockPeakTagRequests, (window as any).__mockActiveTagRequests,
          );
          try {
            await tagGates.get(aid);
            if ((window as any).__mockFailedTagAids.has(aid)) throw new Error("tag fetch failed");
            const album = await invoke("api_album", { id: aid, cookies: args?.cookies });
            const tags = (album as any)?.tags;
            if (!Array.isArray(tags) || !tags.every((tag) => typeof tag === "string")) {
              throw new Error("详情未提供完整标签数据");
            }
            tagCache[aid] = [...new Set(tags.map((tag: string) => tag.trim()).filter(Boolean))];
            localStorage.setItem("jm_mock_favorite_tags", JSON.stringify(tagCache));
            return tagCache[aid];
          } finally {
            (window as any).__mockActiveTagRequests -= 1;
          }
        }
        case "api_local_favorites_scan_latest": {
          const kind = typeof args?.kind === "string" ? args.kind : "all";
          const scanId = typeof args?.scanId === "string" ? args.scanId : "scan-e2e";
          const target = filterFavorites(kind);
          const total = target.length;
          let scanned = 0;
          let updated = 0;
          let failed = 0;

          for (const item of target) {
            if (cancelledScanIds.has(scanId)) {
              emitEvent("local-favorites-scan-progress", {
                scanId,
                aid: "",
                title: "扫描已取消",
                status: "cancelled",
                total,
                scanned,
                updated,
                failed,
              });
              return {
                total,
                scanned,
                updated,
                failed,
                forced: true,
                cancelled: true,
              };
            }

            emitEvent("local-favorites-scan-progress", {
              scanId,
              aid: item.aid,
              title: item.title,
              status: "scanning",
              total,
              scanned,
              updated,
              failed,
              latestChapterSort: null,
            });
            await sleep(scanDelayMs);

            scanned += 1;
            if (item.latestChapterSort) {
              updated += 1;
            }
            emitEvent("local-favorites-scan-progress", {
              scanId,
              aid: item.aid,
              title: item.title,
              status: item.latestChapterSort ? "updated" : "noUpdate",
              total,
              scanned,
              updated,
              failed,
              latestChapterSort: item.latestChapterSort ?? null,
            });
          }

          return {
            total,
            scanned,
            updated,
            failed,
            forced: true,
            cancelled: false,
          };
        }
        case "api_local_favorites_scan_cancel": {
          const scanId = typeof args?.scanId === "string" ? args.scanId : "";
          if (scanId) cancelledScanIds.add(scanId);
          return null;
        }
        case "app_update_check": {
          return updateCheckInfo;
        }
        case "app_update_download": {
          const url = typeof args?.url === "string" ? args.url : "";
          const name = typeof args?.name === "string" ? args.name : "update.bin";
          const steps = [8, 37, 76, 100];
          for (const percent of steps) {
            emitEvent("app-update-download-progress", {
              url,
              downloadedBytes: percent,
              totalBytes: 100,
              percent,
            });
            await sleep(70);
          }
          return { path: updateDownloadPath, name };
        }
        case "plugin:app|version": {
          return appVersion;
        }
        case "api_config_get": {
          return { socksProxy: null };
        }
        case "api_api_base_current": {
          return "https://a.example.com";
        }
        case "api_api_base_list": {
          return domainBases;
        }
        case "api_api_domain_state": {
          return {
            bases: domainBases,
            preferred: localStorage.getItem("jm_mock_preferred_domain"),
            lastReading,
            checks: [...domainChecks],
          };
        }
        case "api_api_base_select": {
          const preferred = typeof args?.base === "string" ? args.base : null;
          if (preferred) {
            localStorage.setItem("jm_mock_preferred_domain", preferred);
          } else {
            localStorage.removeItem("jm_mock_preferred_domain");
          }
          emitEvent("api-domain-state-changed", null);
          return preferred;
        }
        case "api_api_domain_check": {
          const checks = payload.domainChecks ?? [];
          for (const [index, check] of checks.entries()) {
            if (index === 2) await new Promise<void>((resolve) => { finishDomainChecks = resolve; });
            const report = { ...check, checkedAt: Date.now() };
            domainChecks.push(report);
            (args?.progress as { onmessage: (value: typeof report) => void } | undefined)?.onmessage(report);
          }
          emitEvent("api-domain-state-changed", null);
          return null;
        }
        case "api_api_domain_fetch": {
          emitEvent("api-domain-state-changed", null);
          return domainBases;
        }
        case "api_read_cache_stats":
        case "api_read_cache_overview": {
          return cacheOverview();
        }
        case "api_read_cache_remove": {
          cacheItems = cacheItems.filter((item) => item.aid !== String(args?.aid));
          return cacheOverview();
        }
        case "api_read_cache_cleanup": {
          while (cacheItems.length && cacheOverview().totalBytes > Number(args?.maxBytes)) cacheItems.shift();
          return cacheOverview();
        }
        case "api_follow_state_list": {
          return followAids.map((aid) => ({
            aid,
            lastKnownChapterId: "1",
            lastKnownChapterSort: "1",
            updatedAt: Date.now(),
          }));
        }
        case "api_comments": {
          const pages = payload.commentPages ?? [];
          const list = pages[Number(args?.page) - 1] ?? [];
          return { list, total: pages.flat().length, page_count: pages.length };
        }
        case "api_comment_send":
          return null;
        case "api_album": {
          if (payload.albumError) throw new Error(payload.albumError);
          const aid = String(args?.id ?? "0");
          const albumId = typeof payload.albumId === "string" ? payload.albumId : aid;
          const seriesId = typeof payload.albumSeriesId === "string" ? payload.albumSeriesId : albumId;
          const series = albumSeries.length
            ? albumSeries.map((chapter) => ({
                id: chapter.id,
                sort: chapter.sort,
                name: chapter.name,
              }))
            : [{ id: aid, sort: 1, name: "第1话" }];
          return {
            id: albumId,
            series_id: seriesId,
            name: payload.albumTitle ?? `AID ${albumId}`,
            total_photos: payload.albumTotalPhotos,
            author: "mock",
            is_favorite: onlineFavoriteAlbums.has(seriesId),
            tags: Object.prototype.hasOwnProperty.call((window as any).__mockAlbumTags, aid)
              ? (window as any).__mockAlbumTags[aid] : [],
            series,
          };
        }
        case "api_chapter": {
          const id = String(args?.id ?? "1");
          const configured = albumSeries.find((chapter) => chapter.id === id);
          const images = Array.isArray(chapterImages[id])
            ? chapterImages[id]
            : Array.isArray(configured?.images)
              ? configured.images
              : ["00001.jpg"];
          return {
            id,
            series_id: id,
            name: configured?.name ?? "mock chapter",
            series: [{ id, sort: 1, name: "mock chapter" }],
            images,
          };
        }
        case "api_comic_extra_get": {
          const id = String(args?.id);
          const pageCount = payload.cachedComicPageCounts?.[id];
          return pageCount == null ? null : { id, pageCount, updatedAt: 0 };
        }
        case "api_comic_page_count": {
          if (payload.comicPageCountDelayMs) await sleep(payload.comicPageCountDelayMs);
          const id = String(args?.chapterId ?? args?.id);
          const length = chapterImages[id]?.length;
          return length ? length : null;
        }
        case "api_chapter_scramble_id": {
          return 220980;
        }
        case "api_read_offline_cache_get": {
          const album = payload.offlineAlbum;
          if (album && args?.aid !== album.series_id &&
              !(args?.resolveAlbum && album.series.some((chapter) => chapter.id === args?.aid))) return null;
          const chapters = Object.entries(payload.offlineChapterImages ?? {}).map(([id, images]) =>
            [id, { chapter: { id, images }, scrambleId: 220980 }],
          );
          return { aid: album?.series_id ?? String(args?.aid), album, chapters: Object.fromEntries(chapters) };
        }
        case "api_read_offline_cache_upsert_chapter": {
          return null;
        }
        case "api_segmentation_nums": {
          const pictureNames = Array.isArray(args?.pictureNames) ? args.pictureNames : [];
          return pictureNames.map(() => 0);
        }
        case "api_image_descramble_file": {
          const chapterId = String(args?.url ?? "").match(/\/photos\/(\d+)\//)?.[1];
          if (chapterId) await readerImageGates.get(chapterId);
          (window as any).__mockActiveReaderRequests += 1;
          (window as any).__mockPeakReaderRequests = Math.max(
            (window as any).__mockPeakReaderRequests, (window as any).__mockActiveReaderRequests,
          );
          const network = args?.onNetworkProgress;
          const fileName = String(args?.url ?? "").split("/").pop() ?? "";
          const transfer = payload.readerImageTransfers?.[fileName];
          const reportProgress = (elapsedMs: number) => network?.onmessage({
            phase: "progress",
            bytes: (transfer?.bytesPerSecond ?? (window as any).__mockReaderBytesPerSecond) * elapsedMs / 1000,
            elapsedMs,
          });
          let timer: number | undefined;
          if (payload.readerNetworkBytesPerSecond != null || transfer) {
            network?.onmessage({ phase: "start", bytes: 0 });
            network?.onmessage({ phase: "headers", bytes: 0, totalBytes: transfer?.totalBytes });
            timer = window.setInterval(() => reportProgress(250), 250);
          }
          try {
            if (payload.readerImageDelayMs) await sleep(payload.readerImageDelayMs);
            return "/tmp/mock-reader-image.jpg";
          } finally {
            window.clearInterval(timer);
            if (timer != null) {
              const remainingMs = (payload.readerImageDelayMs ?? 0) % 250;
              if (remainingMs > 0) reportProgress(remainingMs);
              network?.onmessage({ phase: "end", bytes: 0, complete: true });
            }
            (window as any).__mockActiveReaderRequests -= 1;
          }
        }
        case "api_local_favorite_has": {
          return favorites.some((item) => item.aid === String(args?.aid));
        }
        case "api_favorite_toggle": {
          const aid = String(args?.aid);
          if (!onlineFavoriteAlbums.delete(aid)) onlineFavoriteAlbums.add(aid);
          return null;
        }
        case "api_read_progress_list": {
          return Object.entries(readProgress).map(([aid, value]) => ({
            aid,
            updatedAt: value.updatedAt ?? 0,
            chapterId: value.chapterId,
            pageIndex: value.pageIndex,
          }));
        }
        case "api_read_cancel": {
          for (const cancel of cachePreparationCancels.get(readKey) ?? []) cancel();
          cachePreparationCancels.delete(readKey);
          return null;
        }
        case "api_read_progress_upsert":
        case "api_read_progress_clear":
        case "api_read_offline_cache_upsert_album":
        case "api_session_clear":
        case "app_update_open":
        case "app_set_appearance":
        case "api_read_cache_refresh":
        case "api_config_set_socks_proxy":
        case "api_api_base_latency":
        case "api_read_progress_export":
        case "api_read_progress_import":
        case "plugin:opener|open_url":
        case "plugin:opener|open_path":
        case "plugin:event|unlisten": {
          const eventId = Number(args?.eventId ?? -1);
          eventListeners.delete(eventId);
          return null;
        }
        case "api_local_favorite_toggle": {
          const aid = String(args?.aid);
          const index = favorites.findIndex((item) => item.aid === aid);
          if (index >= 0) {
            favorites.splice(index, 1);
            return false;
          }
          favorites.push({ aid, title: String(args?.title ?? ""), author: "", coverUrl: "", addedAt: Date.now(), updatedAt: Date.now() });
          return true;
        }
        case "plugin:event|listen": {
          const event = String(args?.event ?? "");
          const handler = Number(args?.handler ?? -1);
          const id = eventListenerId++;
          eventListeners.set(id, { event, handler });
          return id;
        }
        default:
          throw new Error(`Unmocked invoke command: ${cmd}`);
      }
    };

    (window as any).__TAURI_INTERNALS__ = {
      invoke,
      transformCallback: (cb: (payload: unknown) => void) => {
        const id = callbackId++;
        callbacks.set(id, cb);
        return id;
      },
      unregisterCallback: (id: number) => {
        callbacks.delete(id);
      },
      convertFileSrc: () => fallbackCoverDataUrl,
    };
  }, options);
}
