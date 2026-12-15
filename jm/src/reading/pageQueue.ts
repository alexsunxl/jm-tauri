// The render window includes overscan. Only the viewport controls download order.
export type PageViewport = { start: number; end: number; reverse: boolean };

export enum PagePriority {
  Visible,
  Ahead,
  Adjacent,
  ForwardFill,
  Behind,
  Background,
}

export function nextPages(
  total: number,
  viewport: PageViewport,
  foreground: boolean,
  available: number,
  pending: (index: number) => boolean,
) {
  const pages: Array<{ index: number; priority: PagePriority }> = [];
  const start = Math.min(total, Math.max(0, viewport.start));
  const end = Math.min(total, Math.max(start, viewport.end));
  const add = (index: number, priority: PagePriority) => {
    if (pending(index)) pages.push({ index, priority });
  };
  for (let i = start; i < end && pages.length < available; i++) add(i, PagePriority.Visible);

  const reverse = (viewport.reverse && end > 0) || start === total;
  const step = reverse ? -1 : 1;
  const first = reverse ? start - 1 : end;
  const screen = Math.max(1, end - start);
  for (let i = first; i >= 0 && i < total && pages.length < available; i += step) {
    // After one screen ahead, give the adjacent chapter's boundary a turn.
    if (foreground) {
      add(i, Math.abs(i - first) < screen ? PagePriority.Ahead : PagePriority.ForwardFill);
    } else {
      add(i, i === first ? PagePriority.Adjacent : PagePriority.Background);
    }
  }
  for (let i = reverse ? end : start - 1; i >= 0 && i < total && pages.length < available; i -= step) {
    add(i, foreground ? PagePriority.Behind : PagePriority.Background);
  }
  return pages;
}
