import type { ReactNode } from "react";
import { getImgBase } from "../config/endpoints";
import { toText } from "./displayText";

type CommentExpInfo = {
  level_name?: unknown;
  level?: unknown;
};

export type CommentItem = {
  CID?: unknown;
  cid?: unknown;
  comment_id?: unknown;
  commentId?: unknown;
  replies?: unknown;
  UID?: unknown;
  username?: unknown;
  photo?: unknown;
  content?: unknown;
  likes?: unknown;
  addtime?: unknown;
  replys?: unknown;
  expinfo?: CommentExpInfo;
};

function toId(v: unknown): string {
  if (typeof v === "string") return v;
  if (typeof v === "number") return String(v);
  return "";
}

export function commentId(item: CommentItem): string {
  return toId(item?.CID ?? item?.cid ?? item?.comment_id ?? item?.commentId);
}

export function commentUserName(item: CommentItem): string {
  const name = item?.username;
  if (typeof name === "string" && name.trim()) return name.trim();
  return "用户";
}

export function commentAvatar(item: CommentItem): string {
  const photo = item?.photo;
  if (typeof photo !== "string") return "";
  if (photo === "nopic-Male.gif" || photo === "nopic-Female.gif") return "";
  return `${getImgBase()}/media/users/${photo}`;
}

export function commentLevelText(item: CommentItem): string {
  const info = item?.expinfo;
  const levelName = typeof info?.level_name === "string" ? info.level_name.trim() : "";
  const levelRaw = info?.level;
  const levelText = typeof levelRaw === "number" || typeof levelRaw === "string" ? String(levelRaw) : "";
  if (levelName && levelText) return `${levelName} · LV${levelText}`;
  if (levelName) return levelName;
  if (levelText) return `LV${levelText}`;
  return "";
}

export function commentReplies(item: CommentItem): CommentItem[] {
  const list = item?.replys ?? item?.replies;
  return Array.isArray(list) ? (list as CommentItem[]) : [];
}

function sanitizeCommentImageSrc(raw: string): string {
  const trimmed = raw.trim();
  if (!trimmed) return "";
  const lower = trimmed.toLowerCase();
  if (lower.startsWith("javascript:") || lower.startsWith("data:")) return "";
  if (trimmed.startsWith("//")) return `https:${trimmed}`;
  if (trimmed.startsWith("http://") || trimmed.startsWith("https://")) return trimmed;
  if (trimmed.startsWith("/")) return `${getImgBase()}${trimmed}`;
  return `${getImgBase()}/${trimmed.replace(/^\.\//, "")}`;
}

export function renderCommentContent(raw: unknown): ReactNode {
  const text = toText(raw);
  if (!text) return "";
  if (!/[<&]/.test(text)) return text;
  try {
    const doc = new DOMParser().parseFromString(text, "text/html");
    const nodes: ReactNode[] = [];
    let imgIndex = 0;
    const pushText = (val: string) => {
      if (!val) return;
      nodes.push(val);
    };
    const pushBreak = () => {
      if (!nodes.length) return;
      const last = nodes[nodes.length - 1];
      if (typeof last === "string") {
        if (!last.endsWith("\n")) {
          nodes[nodes.length - 1] = `${last}\n`;
        }
        return;
      }
      nodes.push("\n");
    };
    const walk = (node: Node) => {
      if (node.nodeType === Node.TEXT_NODE) {
        pushText(node.textContent ?? "");
        return;
      }
      if (node.nodeType !== Node.ELEMENT_NODE) return;
      const el = node as Element;
      const tag = el.tagName.toLowerCase();
      if (tag === "br") {
        pushBreak();
        return;
      }
      if (tag === "img") {
        const rawSrc = el.getAttribute("src") ?? el.getAttribute("data-src") ?? "";
        const src = sanitizeCommentImageSrc(rawSrc);
        if (src) {
          nodes.push(
            <img
              key={`comment-img-${imgIndex++}`}
              src={src}
              alt="comment"
              className="mt-2 max-w-full rounded-md border border-line"
              loading="lazy"
              referrerPolicy="no-referrer"
            />,
          );
          pushBreak();
        }
        return;
      }
      const isBlock = ["div", "p", "section", "article", "li", "ul", "ol"].includes(tag);
      if (isBlock) pushBreak();
      el.childNodes.forEach(walk);
      if (isBlock) pushBreak();
    };
    doc.body.childNodes.forEach(walk);
    return nodes.length ? nodes : text.replace(/<[^>]*>/g, "");
  } catch {
    return text.replace(/<[^>]*>/g, "");
  }
}
