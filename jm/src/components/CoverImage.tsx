import { useEffect, useState } from "react";

type CoverImageProps = {
  src?: string;
  alt?: string;
  className?: string;
};

const coverCache = new Map<string, string>();
const coverFetches = new Map<string, Promise<string>>();

function immediateCover(src: string): string | null {
  if (!src) return null;
  const cached = coverCache.get(src);
  if (cached) return cached;
  return /^https?:\/\//.test(src) ? null : src;
}

async function fetchCover(src: string): Promise<string> {
  const cached = coverCache.get(src);
  if (cached) return cached;

  const inflight = coverFetches.get(src);
  if (inflight) return inflight;

  const task = (async () => {
    const { invoke, convertFileSrc } = await import("@tauri-apps/api/core");
    const path = await invoke<string>("api_cover_cache", { url: src });
    return convertFileSrc(path, "jmcache");
  })();

  coverFetches.set(src, task);
  try {
    return await task;
  } finally {
    coverFetches.delete(src);
  }
}

function ResolvedCover({ source, alt, className }: Omit<CoverImageProps, "src"> & { source: string }) {
  const [url, setUrl] = useState(() => immediateCover(source));
  const [retryAt, setRetryAt] = useState<number | null>(null);

  useEffect(() => {
    let cancelled = false;
    const immediate = immediateCover(source);
    if (!source || immediate) {
      setUrl(immediate);
      return;
    }
    void (async () => {
      try {
        const url = await fetchCover(source);
        if (!cancelled) setUrl(url);
      } catch {
        if (!cancelled) setUrl(source);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [source, retryAt]);

  if (!url) {
    return <div className={className} />;
  }
  const localCover = url !== source;
  const imageSrc = localCover && retryAt != null ? `${url.split("?")[0]}?cover-retry=${retryAt}` : url;

  return (
    <img
      src={imageSrc}
      alt={alt ?? ""}
      className={className}
      loading="lazy"
      decoding="async"
      onLoad={localCover ? () => { coverCache.set(source, imageSrc); } : undefined}
      onError={localCover ? () => {
        if (coverCache.get(source) === imageSrc) coverCache.delete(source);
        if (retryAt != null) {
          setUrl(source);
        } else {
          setUrl(null);
          setRetryAt(Date.now());
        }
      } : undefined}
    />
  );
}

export default function CoverImage({ src, ...props }: CoverImageProps) {
  const source = src?.trim() ?? "";
  return <ResolvedCover key={source} source={source} {...props} />;
}
