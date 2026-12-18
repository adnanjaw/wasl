import { Fragment, useState } from "react";
import { Check, ChevronDown } from "lucide-react";
import type { RemapAction } from "../types";

export interface ActionOption {
  label: string;
  value: string;
  action: RemapAction;
  group: string;
}

export function sameAction(a: RemapAction, b: RemapAction): boolean {
  if (a.type === "command" && b.type === "command") return a.cmd === b.cmd;
  if (a.type === "scroll" && b.type === "scroll") return a.amount === b.amount;
  if (a.type === "key_combo" && b.type === "key_combo") {
    return a.keys.join("+").toLowerCase() === b.keys.join("+").toLowerCase();
  }
  return a.type === b.type && (a.type === "default" || a.type === "disabled");
}

export function ActionMenu({
  value,
  options,
  disabled,
  onSelect,
}: {
  value: string;
  options: ActionOption[];
  disabled?: boolean;
  onSelect: (val: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const current = options.find((o) => o.value === value) ?? options[0];

  return (
    <div className="relative">
      <button
        type="button"
        disabled={disabled}
        onClick={() => setOpen((o) => !o)}
        className="min-w-[175px] flex items-center justify-between gap-2 text-[12.5px] font-medium px-3 py-1.5 rounded-lg bg-[#F2F2F7] hover:bg-[#E5E5EA] text-[#1D1D1F] dark:bg-[#2C2C2E] dark:hover:bg-[#3A3A3C] dark:text-[#F5F5F7] border border-black/[0.08] dark:border-white/[0.12] transition cursor-pointer disabled:opacity-50"
      >
        <span className="truncate">{current?.label}</span>
        <ChevronDown className="w-3.5 h-3.5 opacity-60 shrink-0" />
      </button>

      {open && (
        <>
          <div className="fixed inset-0 z-30" onClick={() => setOpen(false)} />
          <div className="absolute end-0 mt-1.5 w-56 max-h-64 overflow-y-auto z-40 rounded-xl bg-white dark:bg-[#2C2C2E] border border-black/[0.1] dark:border-white/[0.14] shadow-xl py-1">
            {options.map((opt, i) => {
              const active = opt.value === value;
              return (
                <Fragment key={opt.value}>
                {opt.group !== options[i - 1]?.group && (
                  <div className="px-3 pt-2 pb-1 text-[10.5px] font-semibold uppercase tracking-wide text-[#86868B]">
                    {opt.group}
                  </div>
                )}
                <button
                  type="button"
                  onClick={() => {
                    setOpen(false);
                    onSelect(opt.value);
                  }}
                  className={`w-full px-3 py-2 text-start text-[12.5px] flex items-center justify-between gap-2 transition cursor-pointer ${
                    active
                      ? "bg-[#007AFF] text-white font-medium"
                      : "text-[#1D1D1F] dark:text-[#F5F5F7] hover:bg-black/[0.05] dark:hover:bg-white/[0.08]"
                  }`}
                >
                  <span className="truncate">{opt.label}</span>
                  {active && <Check className="w-3.5 h-3.5 shrink-0" />}
                </button>
                </Fragment>
              );
            })}
          </div>
        </>
      )}
    </div>
  );
}
