import { getImgBase } from "../config/endpoints";

export type ReadImage = { raw: string; url: string; pictureName: string };

export function chapterImagePaths(chapter: unknown): string[] {
  if (!chapter || typeof chapter !== "object" || !("images" in chapter) || !Array.isArray(chapter.images)) {
    return [];
  }
  return chapter.images.filter((path) => typeof path === "string" && path.trim().length > 0);
}

function imageNumber(path: string): number {
  const match = path.match(/\d+/);
  const number = match ? Number(match[0]) : NaN;
  return Number.isFinite(number) ? number : Infinity;
}

export function getChapterImages(chapter: unknown, chapterId: string): ReadImage[] {
  const base = getImgBase();
  return chapterImagePaths(chapter)
    .sort((left, right) => {
      const a = imageNumber(left);
      const b = imageNumber(right);
      if (a === b) return a === Infinity ? left.localeCompare(right) : 0;
      return a - b;
    })
    .map((path) => ({
      raw: path,
      url: /^https?:\/\//.test(path) ? path : path.startsWith("/") ? `${base}${path}` : `${base}/media/photos/${chapterId}/${path}`,
      pictureName: (path.split("/").pop() ?? path).split(".")[0],
    }));
}
