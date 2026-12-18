import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Keyboard, Mouse, Plus } from "lucide-react";
import type { RemapAction } from "../types";
import type { TRANSLATIONS } from "../i18n";
import { keyName } from "../keyNames";
import { ActionMenu, sameAction, type ActionOption } from "./ActionMenu";

/** The left mouse button cannot be changed: there would be no way left to click. A remap saved
 * before that was refused can only be set back to Default. */
const BTN_LEFT = 272;

interface InputProfile {
  device_name: string;
  /** By Linux key code */
  remaps: Record<string, RemapAction>;
}

/** What a mouse button does on Default: the Logitech control with the same default (see i18n). */
const DEFAULT_OF: Record<number, number> = { 273: 81, 274: 82, 275: 83, 276: 86, 277: 86, 278: 83 };

/**
 * Keys and buttons of a keyboard or mouse of any brand. A mouse names its buttons (a few more than
 * it may have), so they are listed like a Logitech mouse's. A keyboard names every key there is, so
 * you press the one you want to change.
 */
export function GenericButtons({
  deviceId,
  options,
  saving,
  t,
  write,
}: {
  deviceId: string;
  /** Includes the one with value "custom" for your own command */
  options: ActionOption[];
  saving: boolean;
  t: (typeof TRANSLATIONS)["en" | "ar"];
  write: (action: () => Promise<void>) => void;
}) {
  const [profile, setProfile] = useState<InputProfile | null>(null);
  const [capturing, setCapturing] = useState(false);
  const [missed, setMissed] = useState(false);
  /** The left button was pressed: it cannot be changed */
  const [leftPressed, setLeftPressed] = useState(false);
  /** Pressed, but no action chosen yet */
  const [pending, setPending] = useState<number | null>(null);
  const [customFor, setCustomFor] = useState<number | null>(null);
  const [customText, setCustomText] = useState("");
  /** The mouse buttons it names, except the left one; empty for a keyboard */
  const [buttons, setButtons] = useState<number[]>([]);

  const reload = useCallback(
    () =>
      invoke<InputProfile>("get_input_profile", { deviceId }).then(setProfile, () =>
        setProfile({ device_name: "", remaps: {} })
      ),
    [deviceId]
  );
  useEffect(() => {
    setPending(null);
    setCustomFor(null);
    void reload();
    invoke<number[]>("list_input_buttons", { deviceId }).then(setButtons, () => setButtons([]));
  }, [reload, deviceId]);

  const set = (code: number, action: RemapAction) =>
    write(async () => {
      await invoke("set_input_remap", { deviceId, code, action });
      setPending((p) => (p === code ? null : p));
      await reload();
    });

  const capture = async () => {
    setCapturing(true);
    setMissed(false);
    setLeftPressed(false);
    try {
      const code = await invoke<number>("capture_input_key", { deviceId });
      if (code === BTN_LEFT) setLeftPressed(true);
      else if (code) setPending(code);
      else setMissed(true);
    } catch {
      setMissed(true);
    } finally {
      setCapturing(false);
    }
  };

  const remaps = profile?.remaps ?? {};
  // Its own buttons first, then other keys that were changed, then the one just pressed
  const codes = [...buttons];
  for (const code of Object.keys(remaps).map(Number)) if (!codes.includes(code)) codes.push(code);
  if (pending !== null && !codes.includes(pending)) codes.push(pending);

  const valueOf = (a?: RemapAction) =>
    !a ? "default" : (options.find((o) => sameAction(o.action, a))?.value ?? (a.type === "command" ? "custom" : "default"));

  return (
    <section className="space-y-2">
      <div>
        <h2 className="px-1 text-[12px] font-semibold uppercase tracking-wide text-[#86868B]">{t.buttonsTitle}</h2>
        <p className="px-1 text-[12px] text-[#86868B]">{t.genericHint}</p>
      </div>

      <div className="rounded-2xl bg-white dark:bg-[#242426] border border-black/[0.08] dark:border-white/[0.1] divide-y divide-black/[0.06] dark:divide-white/[0.08]">
        {codes.length === 0 && <p className="px-4 py-3.5 text-[13px] text-[#86868B]">{t.genericEmpty}</p>}
        {codes.map((code) => {
          const action = remaps[String(code)];
          return (
            <div key={code} className="px-4 py-3 space-y-2">
              <div className="flex items-center justify-between gap-3">
                <span className="inline-flex items-center gap-2 text-[13.5px] font-medium">
                  {code >= 272 && code <= 279 ? (
                    <Mouse className="w-4 h-4 text-[#86868B]" />
                  ) : (
                    <Keyboard className="w-4 h-4 text-[#86868B]" />
                  )}
                  {keyName(code)}
                </span>
                <ActionMenu
                  value={valueOf(action)}
                  disabled={saving}
                  options={code === BTN_LEFT ? options.filter((o) => o.action.type === "default") : options}
                  onSelect={(value) => {
                    if (value === "custom") {
                      setCustomFor(code);
                      setCustomText(action?.type === "command" ? action.cmd : "");
                      return;
                    }
                    setCustomFor(null);
                    const chosen = options.find((o) => o.value === value);
                    if (chosen) set(code, chosen.action);
                  }}
                />
              </div>
              {!action && DEFAULT_OF[code] !== undefined && t.defaultActions[DEFAULT_OF[code]] && (
                <div className="text-[12px] text-[#86868B]">
                  {t.defaultPrefix} {t.defaultActions[DEFAULT_OF[code]]}
                </div>
              )}
              {action?.type === "command" && customFor !== code && (
                <div dir="ltr" className="text-[11px] text-[#86868B] truncate text-end">{action.cmd}</div>
              )}
              {customFor === code && (
                <div className="flex gap-2">
                  <input
                    type="text"
                    dir="ltr"
                    value={customText}
                    onChange={(e) => setCustomText(e.target.value)}
                    placeholder={t.customCmdPlaceholder}
                    className="flex-1 text-[12.5px] px-3 py-1.5 rounded-lg bg-black/[0.04] dark:bg-white/[0.06] border border-black/[0.1] dark:border-white/[0.12] outline-none"
                  />
                  <button
                    type="button"
                    disabled={saving || !customText.trim()}
                    onClick={() => {
                      setCustomFor(null);
                      set(code, { type: "command", cmd: customText.trim() });
                    }}
                    className="px-3 py-1.5 rounded-lg bg-[#007AFF] text-white text-[12.5px] font-medium cursor-pointer disabled:opacity-50"
                  >
                    {t.saveCmd}
                  </button>
                </div>
              )}
            </div>
          );
        })}
      </div>

      <div className="flex items-center gap-3 px-1">
        <button
          type="button"
          disabled={capturing || saving}
          onClick={() => void capture()}
          className="inline-flex items-center gap-1.5 px-3.5 py-1.5 rounded-lg bg-[#007AFF] text-white text-[12.5px] font-medium cursor-pointer disabled:opacity-60"
        >
          <Plus className="w-3.5 h-3.5" />
          {capturing ? t.genericPress : t.genericAdd}
        </button>
        {missed && <span className="text-[12px] text-[#FF9500]">{t.genericMissed}</span>}
        {leftPressed && <span className="text-[12px] text-[#FF9500]">{t.genericLeftButton}</span>}
      </div>
    </section>
  );
}
