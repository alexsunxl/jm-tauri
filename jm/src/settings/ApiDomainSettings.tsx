import { useCallback, useEffect, useRef, useState } from "react";
import { Channel, invoke } from "@tauri-apps/api/core";
import { Loader2, RefreshCw } from "lucide-react";
import { useToast } from "../components/Toast";

type CheckKind = "latest" | "reading";
type CheckStatus = "ok" | "timeout" | "network" | "http" | "session" | "api" | "invalid" | "emptyImages";

type DomainCheck = {
  base: string;
  kind: CheckKind;
  status: CheckStatus;
  ms: number;
  httpStatus: number | null;
  checkedAt: number;
};

type DomainState = {
  bases: string[];
  preferred: string | null;
  lastReading: { base: string; fallbackFrom: string | null } | null;
  checks: DomainCheck[];
};

const EMPTY_STATE: DomainState = { bases: [], preferred: null, lastReading: null, checks: [] };
const CHECK_MAX_AGE_MS = 10 * 60 * 1000;
const DOMAIN_STATE_CHANGED = "api-domain-state-changed";
const ACTION_CLASS = "flex h-8 items-center gap-1 rounded-md border border-line bg-panel px-2 text-xs text-ink-secondary hover:bg-subtle disabled:opacity-60";

function checkLabel(check?: DomainCheck): string {
  if (!check) return "未检测";
  switch (check.status) {
    case "ok": return `正常 ${check.ms} ms`;
    case "emptyImages": return `图片列表为空（HTTP ${check.httpStatus}）`;
    case "timeout": return "超时";
    case "network": return "连接失败";
    case "http": return `HTTP ${check.httpStatus}`;
    case "session": return "需要登录验证";
    case "api": return "接口返回错误";
    case "invalid": return "返回数据无效";
  }
}

function mergeChecks(previous: DomainCheck[], updates: DomainCheck[]): DomainCheck[] {
  const byKind = new Map(previous.map((check) => [`${check.kind}:${check.base}`, check]));
  for (const check of updates) {
    const key = `${check.kind}:${check.base}`;
    if ((byKind.get(key)?.checkedAt ?? 0) <= check.checkedAt) byKind.set(key, check);
  }
  return [...byKind.values()];
}

function DomainCheckCell(props: { label: string; check?: DomainCheck; pending: boolean }) {
  const stale = props.check && Date.now() - props.check.checkedAt >= CHECK_MAX_AGE_MS;
  const tone = props.pending || !props.check || stale ? "text-ink-muted"
    : props.check.status === "ok" ? "text-success"
      : props.check.status === "session" ? "text-ink-muted" : "text-danger";
  const title = props.check ? new Date(props.check.checkedAt).toLocaleString() : undefined;

  return (
    <span className={`min-w-0 break-words ${tone}`} title={title}>
      {props.label} · {props.pending ? "检测中…" : checkLabel(props.check)}
      {!props.pending && stale ? "（上次检测）" : ""}
    </span>
  );
}

export default function ApiDomainSettings() {
  const { showToast } = useToast();
  const [state, setState] = useState(EMPTY_STATE);
  const [loaded, setLoaded] = useState(false);
  const [checking, setChecking] = useState(false);
  const [completed, setCompleted] = useState<string[]>([]);
  const [refreshing, setRefreshing] = useState(false);
  const [saving, setSaving] = useState(false);
  const requestId = useRef(0);

  const sync = useCallback(async () => {
    const id = ++requestId.current;
    try {
      const next = await invoke<DomainState>("api_api_domain_state");
      if (id !== requestId.current) return;
      setState((previous) => ({
        ...next,
        checks: mergeChecks(previous.checks, next.checks).filter((check) => next.bases.includes(check.base)),
      }));
    } finally {
      if (id === requestId.current) setLoaded(true);
    }
  }, []);

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | undefined;
    const reload = () => void sync().catch(() => undefined);
    reload();
    void import("@tauri-apps/api/event").then(({ listen }) => listen(DOMAIN_STATE_CHANGED, reload)).then((off) => {
      if (cancelled) {
        off();
      } else {
        unlisten = off;
        reload();
      }
    }).catch(() => undefined);
    return () => {
      cancelled = true;
      ++requestId.current;
      unlisten?.();
    };
  }, [sync]);

  async function refresh() {
    setRefreshing(true);
    try {
      await invoke("api_api_domain_fetch");
      await sync();
    } catch (error) {
      showToast({ ok: false, text: `更新域名列表失败：${String(error)}` });
    } finally {
      setRefreshing(false);
    }
  }

  async function select(base: string | null) {
    setSaving(true);
    try {
      const preferred = await invoke<string | null>("api_api_base_select", { base });
      setState((previous) => ({ ...previous, preferred }));
    } catch (error) {
      showToast({ ok: false, text: `保存首选域名失败：${String(error)}` });
    } finally {
      setSaving(false);
    }
  }

  async function check() {
    setCompleted([]);
    setChecking(true);
    const progress = new Channel<DomainCheck>((result) => {
      setState((previous) => ({ ...previous, checks: mergeChecks(previous.checks, [result]) }));
      setCompleted((previous) => [...previous, `${result.kind}:${result.base}`]);
    });
    try {
      await invoke("api_api_domain_check", { progress });
      await sync();
    } catch (error) {
      showToast({ ok: false, text: `域名检测失败：${String(error)}` });
    } finally {
      setChecking(false);
    }
  }

  const lastCheckedAt = Math.max(0, ...state.checks.map((result) => result.checkedAt));

  return (
    <section className="rounded-lg border border-line bg-panel p-4 shadow-sm" aria-labelledby="api-domains-title">
      <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
        <h2 id="api-domains-title" className="text-sm font-medium text-ink">API 域名</h2>
        <div className="flex items-center gap-2">
          <button type="button" className={ACTION_CLASS} disabled={refreshing} onClick={() => void refresh()}>
            {refreshing ? <Loader2 className="h-3 w-3 animate-spin" /> : <RefreshCw className="h-3 w-3" />}
            {refreshing ? "更新中…" : "更新列表"}
          </button>
          <button type="button" className={ACTION_CLASS} disabled={checking || !state.bases.length} onClick={() => void check()}>
            {checking && <Loader2 className="h-3 w-3 animate-spin" />}
            {checking ? "检测中…" : "检测域名"}
          </button>
        </div>
      </div>
      <div className="mb-3 break-all text-xs text-ink-muted" aria-live="polite">
        阅读实际使用 · {state.lastReading?.base ?? "暂无成功记录"}
        {state.lastReading?.fallbackFrom && <div>已从 {state.lastReading.fallbackFrom} 自动切换</div>}
      </div>
      {lastCheckedAt > 0 && (
        <div className="mb-2 text-xs text-ink-muted">
          上次检测 {new Date(lastCheckedAt).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" })}
        </div>
      )}
      <fieldset disabled={saving || !loaded} className="min-w-0">
        <legend className="mb-1 text-xs text-ink-muted">首选域名</legend>
        <label className="flex cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-xs text-ink hover:bg-subtle">
          <input type="radio" name="api-domain-preference" checked={state.preferred === null} onChange={() => void select(null)} />
          自动选择
        </label>
        {state.preferred && !state.bases.includes(state.preferred) && (
          <div className="break-all px-2 py-1 text-xs text-warning">已保存的首选域名 {state.preferred} 不在当前列表</div>
        )}
        {state.bases.map((base) => (
          <div key={base} className="border-t border-line-soft px-2 py-1.5 text-xs">
            <label className="flex cursor-pointer items-center gap-2 break-all py-0.5 text-ink">
              <input type="radio" name="api-domain-preference" checked={state.preferred === base} onChange={() => void select(base)} />
              {base}
            </label>
            <div className="grid grid-cols-2 gap-2 pl-5">
              <DomainCheckCell label="列表" check={state.checks.find((item) => item.base === base && item.kind === "latest")}
                pending={checking && !completed.includes(`latest:${base}`)} />
              <DomainCheckCell label="阅读" check={state.checks.find((item) => item.base === base && item.kind === "reading")}
                pending={checking && !completed.includes(`reading:${base}`)} />
            </div>
          </div>
        ))}
        {loaded && state.bases.length === 0 && <div className="px-2 py-1 text-xs text-ink-muted">暂无域名</div>}
      </fieldset>
    </section>
  );
}
