/** Form pieces shared by the settings sections. */
export const input = "w-full rounded-md border border-slate-700 bg-slate-950 px-2.5 py-1.5 outline-none focus:border-sky-500";

export function Row({ label, hint, children }: { label: string; hint?: string; children: React.ReactNode }) {
  return (
    <label className="flex items-center gap-4 py-2">
      <span className="w-56 shrink-0">
        <span className="block">{label}</span>
        {hint && <span className="block text-xs text-slate-500">{hint}</span>}
      </span>
      <span className="flex min-w-0 flex-1 items-center gap-2">{children}</span>
    </label>
  );
}

export function Check({ checked, disabled, onChange }: { checked: boolean; disabled?: boolean; onChange: (v: boolean) => void }) {
  return <input type="checkbox" className="setting-check h-4 w-4 accent-sky-500 disabled:opacity-40" checked={checked} disabled={disabled} onChange={(e) => onChange(e.target.checked)} />;
}
