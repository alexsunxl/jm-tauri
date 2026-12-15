

export function toText(v: unknown): string {
  if (typeof v === "string") return v;
  if (typeof v === "number") return String(v);
  if (Array.isArray(v)) return v.map((x) => toText(x)).filter(Boolean).join(", ");
  return "";
}

function splitAuthors(raw: string): string[] {
  return raw
    .split(/[、,，]/)
    .map((s) => s.trim())
    .filter(Boolean);
}

export function normalizeAuthorList(v: unknown): string[] {
  if (Array.isArray(v)) {
    const out: string[] = [];
    for (const item of v) {
      const text = toText(item);
      if (!text) continue;
      out.push(...splitAuthors(text));
    }
    return out;
  }
  if (typeof v === "string") return splitAuthors(v);
  if (typeof v === "number") return [String(v)];
  return [];
}
