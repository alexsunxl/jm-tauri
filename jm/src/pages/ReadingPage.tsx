import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { Session } from "../auth/session";
import { getImgBase } from "../config/endpoints";
import { formatChapterTitle, toNavigationId } from "../reading/navigation";
import type { ChapterNavItem, ReadingWork } from "../reading/navigation";
import { loadReadingAlbum } from "../reading/album";
import { ReaderLoadGovernor } from "../reading/loadGovernor";
import ReadingPageMenu from "./ReadingPageMenu";
import ReadingPullContainer from "./ReadingPullContainer";
import { DEFAULT_READ_IMG_SCALE, MAX_READ_IMG_SCALE, MIN_READ_IMG_SCALE } from "../settings/userSettings";
import { useReadSettingsState } from "../reading/useReadSettingsState";
import { ReadingChapterSegment } from "../reading/ReadingChapterSegment";
import { useContinuousReading } from "../reading/useContinuousReading";
import { useLocalFavorite } from "../favorites/useLocalFavorite";

function isEditingKeyTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  if (target.isContentEditable) return true;
  return ["INPUT", "SELECT", "TEXTAREA"].includes(target.tagName);
}

export default function ReadingPage(props: {
  session: Session | null;
  work: ReadingWork;
  aid: string;
  chapterId: string;
  chapterTitle: string;
  chapters: ChapterNavItem[];
  startPage?: number;
  backLabel?: string;
  onBack: () => void;
  onGoHome: () => void;
  onOpenChapter: (chapterId: string, chapterTitle: string) => void;
}) {
  const {
    wheelMultiplierRef,
    maxConcurrencyRef,
    wheelMultiplier,
    localScale,
    effectiveScale,
    handleLocalScaleChange,
    handleLocalScaleReset,
    handleLocalScaleFollow,
    handleWheelMultiplierChange,
    continuousReading,
    handleContinuousReadingChange,
  } = useReadSettingsState(props.aid);
  const loadGovernor = useMemo(() => new ReaderLoadGovernor(), [props.aid]);
  useEffect(() => {
    const timer = window.setInterval(() => loadGovernor.tick(performance.now()), 250);
    return () => window.clearInterval(timer);
  }, [loadGovernor]);
  const rootRef = useRef<HTMLDivElement | null>(null);
  const [headerVisible, setHeaderVisible] = useState(false);
  const [albumMeta, setAlbumMeta] = useState<{ title: string; author: string } | null>(null);

  const {
    routeKey,
    sortedChapters,
    hasMultipleChapters,
    activeActivity,
    adjacentChapter,
    nextChapter,
    segmentIndices,
    handleOpenChapter,
    handlePreloadReady,
    handleSegmentActivity,
    handleSectionRef,
    handleRegisterReload,
    handleRefresh,
  } = useContinuousReading(props, continuousReading);
  const leavingRef = useRef(false);
  useEffect(() => {
    leavingRef.current = false;
  }, [routeKey]);

  const rootAid = props.aid;
  useEffect(() => {
    let cancelled = false;
    void (async () => {
      if (props.work.title || props.work.offline || !props.session) {
        setAlbumMeta({ title: props.work.title ?? "", author: props.work.author ?? "" });
        return;
      }
      try {
        const { work } = await loadReadingAlbum(rootAid, props.session.cookies);
        if (!cancelled) setAlbumMeta({ title: work.title ?? "", author: work.author ?? "" });
      } catch {
        if (!cancelled) setAlbumMeta(null);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [props.session, props.work.title, props.work.author, props.work.offline, rootAid]);

  const localFavTitle = useMemo(
    () => albumMeta?.title || "AID " + rootAid,
    [albumMeta?.title, rootAid],
  );
  const coverUrl = useMemo(
    () => getImgBase() + "/media/albums/" + rootAid + "_3x4.jpg",
    [rootAid],
  );

  const { isLocalFav, localFavBusy, toggleLocalFavorite } = useLocalFavorite({
    aid: rootAid,
    title: localFavTitle,
    author: albumMeta?.author ?? "",
    coverUrl,
    addedMessage: "已添加本地收藏",
  });

  const handleGoHome = useCallback(() => {
    leavingRef.current = true;
    props.onGoHome();
  }, [props.onGoHome]);

  const handleBack = useCallback(() => {
    leavingRef.current = true;
    props.onBack();
  }, [props.onBack]);

  useEffect(() => {
    const element = rootRef.current;
    if (!element) return;
    const onWheel = (event: WheelEvent) => {
      if (leavingRef.current || event.ctrlKey || event.metaKey || event.shiftKey) return;
      let deltaPx = event.deltaY;
      if (event.deltaMode === 1) deltaPx *= 16;
      else if (event.deltaMode === 2) deltaPx *= window.innerHeight;
      if (event.deltaMode !== 1 && Math.abs(deltaPx) < 60) return;
      event.preventDefault();
      window.scrollBy({
        top: deltaPx * wheelMultiplierRef.current,
        left: 0,
        behavior: "auto",
      });
    };
    element.addEventListener("wheel", onWheel, { passive: false });
    return () => element.removeEventListener("wheel", onWheel);
  }, [wheelMultiplierRef]);

  const triggerMenu = useCallback(() => setHeaderVisible((visible) => !visible), []);

  useLayoutEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing || isEditingKeyTarget(event.target)) return;
      if (event.key === "Escape") {
        event.preventDefault();
        // 与移动端中央点击一致：切换菜单（开/关），否则桌面端打开后无法用键盘关闭
        triggerMenu();
        return;
      }
      if (
        (event.key === "ArrowLeft" || event.key === "ArrowRight") &&
        !event.repeat &&
        !event.altKey &&
        !event.ctrlKey &&
        !event.metaKey &&
        !event.shiftKey &&
        window.matchMedia("(min-width: 768px)").matches
      ) {
        event.preventDefault();
        const target = adjacentChapter(event.key === "ArrowLeft" ? -1 : 1);
        if (target) {
          const title = formatChapterTitle(target);
          handleOpenChapter(
            toNavigationId(target.id),
            title,
            "正在切换到" + (event.key === "ArrowLeft" ? "上一话 " : "下一话 ") + title,
          );
        }
        return;
      }
      if (
        event.key === "Backspace" &&
        !event.repeat &&
        !event.altKey &&
        !event.ctrlKey &&
        !event.metaKey &&
        !event.shiftKey
      ) {
        event.preventDefault();
        handleBack();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [adjacentChapter, handleBack, handleOpenChapter, triggerMenu]);

  return (
    <ReadingPullContainer
      rootRef={rootRef}
      className="safe-area-top min-h-screen bg-canvas p-4 text-ink sm:p-6"
      loading={false}
      onRefresh={handleRefresh}
      canPullUp={Boolean(nextChapter) && !continuousReading}
      onPullUp={() => {
        if (nextChapter) {
          handleOpenChapter(toNavigationId(nextChapter.id), formatChapterTitle(nextChapter));
        }
      }}
      resetKey={props.chapterId + "-" + (continuousReading ? "continuous" : "single")}
      onRootClick={(event) => {
        const target = event.target as HTMLElement | null;
        if (target?.closest("button, a, input, select, textarea")) return;
        const x = (event as unknown as MouseEvent).clientX;
        const y = (event as unknown as MouseEvent).clientY;
        const inCenter =
          x > window.innerWidth * 0.15 &&
          x < window.innerWidth * 0.85 &&
          y > window.innerHeight * 0.2 &&
          y < window.innerHeight * 0.85;
        if (inCenter) triggerMenu();
      }}
    >
      <div className="mx-auto flex w-full min-w-0 max-w-[900px] flex-col gap-4">
        <ReadingPageMenu
          visible={headerVisible}
          chapterTitle={hasMultipleChapters ? activeActivity.chapterTitle : ""}
          chapters={sortedChapters}
          chapterId={activeActivity.chapterId}
          onOpenChapter={handleOpenChapter}
          localFavBusy={localFavBusy}
          isLocalFav={isLocalFav}
          onToggleLocalFav={toggleLocalFavorite}
          onGoHome={handleGoHome}
          onBack={handleBack}
          backLabel={props.backLabel}
          onClose={() => setHeaderVisible(false)}
          localScale={localScale}
          effectiveScale={effectiveScale}
          minScalePercent={Math.round(MIN_READ_IMG_SCALE * 100)}
          maxScalePercent={Math.round(MAX_READ_IMG_SCALE * 100)}
          defaultScalePercent={Math.round(DEFAULT_READ_IMG_SCALE * 100)}
          onLocalScaleChange={handleLocalScaleChange}
          onLocalScaleReset={handleLocalScaleReset}
          onLocalScaleFollow={handleLocalScaleFollow}
          wheelMultiplier={wheelMultiplier}
          onWheelMultiplierChange={handleWheelMultiplierChange}
          continuousReading={continuousReading}
          onContinuousReadingChange={handleContinuousReadingChange}
        />

        {segmentIndices.map((chapterIndex) => {
          const chapterItem = sortedChapters[chapterIndex];
          if (!chapterItem) return null;
          const chapterId = toNavigationId(chapterItem.id);
          return (
            <ReadingChapterSegment
              key={chapterId}
              session={props.session}
              offline={props.work.offline}
              aid={props.aid}
              chapterItem={chapterItem}
              startPage={chapterId === props.chapterId ? props.startPage : undefined}
              readTitle={localFavTitle}
              coverUrl={coverUrl}
              effectiveScale={effectiveScale}
              active={chapterId === activeActivity.chapterId}
              showBoundary={continuousReading && hasMultipleChapters}
              maxConcurrencyRef={maxConcurrencyRef}
              loadGovernor={loadGovernor}
              onActivity={handleSegmentActivity}
              onPreloadReady={handlePreloadReady}
              onRegisterReload={handleRegisterReload}
              sectionRef={handleSectionRef}
            />
          );
        })}

        {activeActivity.total > 0 ? (
          <div className="fixed bottom-6 right-4 z-30 rounded-full bg-black/50 px-3 py-1 text-xs text-white shadow-md backdrop-blur">
            {activeActivity.page}/{activeActivity.total}
          </div>
        ) : null}
      </div>
    </ReadingPullContainer>
  );
}
