import { Loader2 } from "lucide-react";
import type { LucideIcon } from "lucide-react";

export function DetailHeaderAction({ icon: Icon, label, busy, disabled, pressed, onClick, title }: {
  icon: LucideIcon;
  label: string;
  busy: boolean;
  disabled?: boolean;
  pressed?: boolean;
  onClick: () => void;
  title?: string;
}) {
  return (
    <button
      type="button"
      className="flex h-12 min-w-0 flex-col items-center justify-center gap-1 whitespace-nowrap rounded-md border border-line bg-panel px-1 text-xs font-medium leading-none text-ink hover:bg-subtle disabled:opacity-60 aria-pressed:border-line-strong aria-pressed:bg-pressed aria-pressed:text-ink-strong sm:h-11 sm:flex-row sm:gap-2 sm:text-sm"
      disabled={disabled || busy}
      aria-busy={busy || undefined}
      aria-pressed={pressed}
      onClick={onClick}
      title={title}
    >
      {busy ? (
        <Loader2 className="h-4 w-4 shrink-0 motion-safe:animate-spin" aria-hidden="true" />
      ) : (
        <Icon className={`h-4 w-4 shrink-0 ${pressed ? "fill-current" : ""}`} aria-hidden="true" />
      )}
      <span>{label}</span>
    </button>
  );
}
