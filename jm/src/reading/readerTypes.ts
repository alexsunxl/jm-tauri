import type { PageTransfer } from "./PageDownloadRing";

export type ProcessedMap = Record<number, { url?: string; error?: string; retries?: number; refresh?: boolean }>;
export type PageTransfers = Partial<Record<number, PageTransfer>>;

export type Ref<T> = { current: T };

export type ChapterMeta = {
  chapterId: string;
  chapterSort?: string;
  chapterName: string;
};

export type ReadingSegmentActivity = {
  chapterId: string;
  chapterTitle: string;
  page: number;
  total: number;
};
