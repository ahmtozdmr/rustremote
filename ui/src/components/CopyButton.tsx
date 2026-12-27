import { useEffect, useState } from "react";
import { api } from "../api";
import { t } from "../i18n";

interface Props {
  /** Null = there is nothing to copy yet; a click then calls `onMissing`. */
  text: string | null;
  onMissing?: () => void;
  /** Written beside the icon. */
  label?: string;
  className?: string;
  /** A code that opens something: copied like a password and cleared after 30 s. */
  secret?: boolean;
}

const small = "rounded px-1.5 py-0.5 text-xs opacity-80 hover:bg-white/10 hover:opacity-100";

/** Small copy icon beside a text; turns into "Copied" for a moment. */
export default function CopyButton({ text, onMissing, label, className = small, secret = false }: Props) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(false), 1500);
    return () => window.clearTimeout(timer);
  }, [copied]);
  return (
    <button
      type="button"
      data-copy
      title={t("common.copy")}
      aria-label={t("common.copy")}
      className={`flex shrink-0 items-center gap-1 ${className}`}
      onClick={(e) => {
        e.stopPropagation();
        if (text === null) {
          onMissing?.();
          return;
        }
        (secret ? api.secretCopy(text) : navigator.clipboard.writeText(text))
          .then(() => setCopied(true))
          .catch(() => undefined);
      }}
    >
      {copied ? (
        <span role="status">✓ {t("common.copied")}</span>
      ) : (
        <>
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinejoin="round" aria-hidden="true">
            <rect x="8.5" y="8.5" width="11.5" height="11.5" rx="2" />
            <path d="M15.5 8.5V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v7.5a2 2 0 0 0 2 2h2.5" />
          </svg>
          {label}
        </>
      )}
    </button>
  );
}
