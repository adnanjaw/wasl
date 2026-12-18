import { Fragment, useCallback, useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  AlertTriangle,
  Bluetooth,
  Check,
  ChevronDown,
  Copy,
  Moon,
  RefreshCw,
  RotateCcw,
  Sun,
  Usb,
  X,
  Zap,
} from "lucide-react";
import type {
  ControlInfo,
  DashboardPayload,
  DeviceProfile,
  DeviceSettingsSnapshot,
  DeviceView,
  GestureMappings,
  RemapAction,
} from "./types";
import { DeviceIllustration } from "./components/DeviceIllustration";
import { ActionMenu, sameAction, type ActionOption } from "./components/ActionMenu";
import { BatteryStatus, batteryText, isBatteryCritical, isBatteryOnly, isInputDevice, isOtherBrand, isRatbagDevice, shownName } from "./components/Battery";
import { GenericButtons } from "./components/GenericButtons";
import { DeviceIcon } from "./components/DeviceIcon";
import { BatteryHistory } from "./components/BatteryHistory";
import { deviceMapFor } from "./components/DeviceMap";
import { LightCheck, type Measured } from "./components/LightCheck";
import { KeyCap } from "./components/KeySymbol";
import { PerAppRules } from "./components/PerAppRules";
import { SettingsPanel, TryThis } from "./components/SettingsPanel";
import { RatbagPanel } from "./components/RatbagPanel";
import { controlName, GESTURE_BUTTON_CID, isRemappable } from "./controls";
import { AI_ASSISTANTS, AI_KEY_CIDS, openUrl } from "./aiAssistants";
import { TRANSLATIONS, type Lang } from "./i18n";

interface FormattedError {
  code: string;
  message: string;
  raw: string;
}

function formatUserError(raw: string): FormattedError {
  const lower = raw.toLowerCase();
  if (lower.includes("profile file") || lower.includes("backup")) {
    return { code: "ERR-FILE", message: raw.replace(/^org\.freedesktop\.DBus\.Error\.\w+: /, ""), raw };
  }
  if (lower.includes("extension") || lower.includes("gsettings")) {
    return { code: "ERR-EXTENSION", message: raw.replace(/^org\.freedesktop\.DBus\.Error\.\w+: /, ""), raw };
  }
  if (lower.includes("permission denied")) {
    return {
      code: "ERR-IO-PERM",
      message: "Device permission denied. Make sure udev rules are installed and reload udev.",
      raw,
    };
  }
  if (lower.includes("timed out")) {
    return {
      code: "ERR-HIDPP-TIMEOUT",
      message: "The device did not respond in time. Wake the device and try again.",
      raw,
    };
  }
  const hexMatch = raw.match(/\(0x([0-9a-fA-F]{2})\)/);
  if (hexMatch) {
    return {
      code: `ERR-HIDPP-${hexMatch[1].toUpperCase()}`,
      message: "The device firmware rejected this command. Another Logitech tool may be interfering.",
      raw,
    };
  }
  return {
    code: "ERR-DEVICE",
    message: "An unexpected device communication error occurred.",
    raw,
  };
}

export default function App() {
  const [data, setData] = useState<DashboardPayload | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [settingsById, setSettingsById] = useState<Record<string, DeviceSettingsSnapshot>>({});
  const [profileByName, setProfileByName] = useState<Record<string, DeviceProfile>>({});
  const [controls, setControls] = useState<DeviceSettingsSnapshot["controls"]>([]);
  const [controlsLoading, setControlsLoading] = useState(false);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [saving, setSaving] = useState(false);
  const [toast, setToast] = useState<string | null>(null);
  const [error, setError] = useState<FormattedError | null>(null);
  const [copiedError, setCopiedError] = useState(false);
  const [tab, setTab] = useState<"settings" | "buttons" | "battery" | "diagnostics">("settings");
  const [dark, setDark] = useState<boolean>(() => {
    const saved = localStorage.getItem("wasl.theme");
    return saved ? saved === "dark" : true;
  });
  const [lang, setLang] = useState<Lang>(() => {
    const saved = localStorage.getItem("wasl.lang");
    return saved === "ar" ? "ar" : "en";
  });
  const [undoFn, setUndoFn] = useState<(() => Promise<void>) | null>(null);
  const [customCmdCid, setCustomCmdCid] = useState<number | null>(null);
  const [customCmdText, setCustomCmdText] = useState("");
  const [confirmRestore, setConfirmRestore] = useState(false);
  const [lightById, setLightById] = useState<Record<string, Measured>>({});
  const [activeCid, setActiveCid] = useState<number | null>(null);
  const [scrollTarget, setScrollTarget] = useState<string | null>(null);
  const [ideasSeen, setIdeasSeen] = useState<string[]>(() => {
    try {
      const saved: unknown = JSON.parse(localStorage.getItem("wasl.ideasSeen") ?? "[]");
      return Array.isArray(saved) ? saved.filter((key) => typeof key === "string") : [];
    } catch {
      return [];
    }
  });

  const t = TRANSLATIONS[lang];

  useEffect(() => {
    document.documentElement.classList.toggle("dark", dark);
    localStorage.setItem("wasl.theme", dark ? "dark" : "light");
  }, [dark]);

  useEffect(() => {
    document.documentElement.dir = lang === "ar" ? "rtl" : "ltr";
    document.documentElement.lang = lang;
    localStorage.setItem("wasl.lang", lang);
  }, [lang]);

  useEffect(() => {
    localStorage.setItem("wasl.ideasSeen", JSON.stringify(ideasSeen));
  }, [ideasSeen]);

  const showToast = (msg: string) => {
    setToast(msg);
    window.setTimeout(() => setToast(null), 2200);
  };

  const load = useCallback(async (mode: "initial" | "manual" | "auto") => {
    try {
      setError(null);
      if (mode === "manual") setRefreshing(true);
      else if (mode === "initial") setLoading(true);

      const cmd = mode === "manual" ? "refresh_dashboard" : "get_dashboard_state";
      const payload = await invoke<DashboardPayload>(cmd);
      setData(payload);
      const received = Date.now();
      setLightById(
        Object.fromEntries(
          payload.light.map((l) => [l.device_id, { lux: l.lux, at: received - l.seconds_ago * 1000 }])
        )
      );
      setSelectedId((prev) => {
        if (prev && payload.devices.some((d) => d.id === prev)) return prev;
        return payload.devices[0]?.id ?? null;
      });
    } catch (err) {
      if (mode !== "auto") {
        setError(formatUserError(err instanceof Error ? err.message : String(err)));
      }
    } finally {
      setLoading(false);
      setRefreshing(false);
    }
  }, []);

  useEffect(() => {
    void load("initial");
    const timer = window.setInterval(() => {
      void load("auto");
    }, 15000);
    // The daemon says so when a device or its battery changes; the timer is for running without it
    const listening = listen("devices-changed", () => void load("auto"));
    return () => {
      window.clearInterval(timer);
      void listening.then((stop) => stop());
    };
  }, [load]);

  const selectedDevice: DeviceView | null = useMemo(() => {
    if (!data?.devices.length) return null;
    return data.devices.find((d) => d.id === selectedId) ?? data.devices[0];
  }, [data, selectedId]);

  const settings = selectedDevice ? (settingsById[selectedDevice.id] ?? null) : null;
  const profile = selectedDevice ? (profileByName[selectedDevice.name] ?? null) : null;

  const loadDeviceDetails = useCallback(async (dev: DeviceView | null) => {
    if (!dev || isOtherBrand(dev)) return;
    try {
      const [s, p] = await Promise.all([
        invoke<DeviceSettingsSnapshot>("get_device_settings", { deviceId: dev.id }),
        invoke<DeviceProfile>("get_device_profile", { deviceName: dev.name }),
      ]);
      setSettingsById((prev) => {
        const old = prev[dev.id];
        return {
          ...prev,
          [dev.id]: {
            dpi: s.dpi ?? old?.dpi ?? null,
            smart_shift: s.smart_shift ?? old?.smart_shift ?? null,
            hires_wheel: s.hires_wheel ?? old?.hires_wheel ?? null,
            thumb_wheel: s.thumb_wheel ?? old?.thumb_wheel ?? null,
            fn_inverted: s.fn_inverted !== null ? s.fn_inverted : (old?.fn_inverted ?? null),
            host_info: s.host_info ?? old?.host_info ?? null,
            os_platform: s.os_platform !== null ? s.os_platform : (old?.os_platform ?? null),
            controls: s.controls.length ? s.controls : (old?.controls ?? []),
          },
        };
      });
      setProfileByName((prev) => ({ ...prev, [dev.name]: p }));
    } catch (err) {
      // Keep showing the last known state if the device is just asleep
      const shown = formatUserError(err instanceof Error ? err.message : String(err));
      if (shown.code === "ERR-FILE") setError(shown);
    }
  }, []);

  useEffect(() => {
    if (!confirmRestore) return;
    const timer = window.setTimeout(() => setConfirmRestore(false), 5000);
    return () => window.clearTimeout(timer);
  }, [confirmRestore]);

  useEffect(() => {
    setUndoFn(null);
    setConfirmRestore(false);
    setActiveCid(null);
    setControls([]);
    void loadDeviceDetails(selectedDevice);
  }, [selectedDevice?.id, loadDeviceDetails]);

  // Other brands: an overview, a battery history and, for keyboards and mice, their keys
  const batteryOnly = selectedDevice !== null && isBatteryOnly(selectedDevice);
  const anyBrand = selectedDevice !== null && isInputDevice(selectedDevice);
  // A gaming mouse only ratbagd knows: its own settings, no keys to remap
  const ratbagOnly = selectedDevice !== null && isRatbagDevice(selectedDevice);
  const otherBrand = batteryOnly || anyBrand || ratbagOnly;
  const noButtons = batteryOnly || ratbagOnly;
  useEffect(() => {
    if ((noButtons && tab === "buttons") || (otherBrand && tab === "diagnostics")) setTab("settings");
  }, [noButtons, otherBrand, tab]);

  useEffect(() => {
    if (!selectedDevice || isOtherBrand(selectedDevice)) return;
    let cancelled = false;
    setControlsLoading(true);
    invoke<DeviceSettingsSnapshot["controls"]>("get_device_controls", {
      deviceId: selectedDevice.id,
    })
      .then((list) => {
        if (!cancelled) setControls(list);
      })
      .catch(() => {
        if (!cancelled) setControls([]);
      })
      .finally(() => {
        if (!cancelled) setControlsLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [selectedDevice?.id]);

  useEffect(() => {
    if (tab !== "buttons" || controlsLoading || !scrollTarget) return;
    const cid = Number(scrollTarget.replace("control-", ""));
    if (cid) setActiveCid(cid);
    document.getElementById(scrollTarget)?.scrollIntoView({ behavior: "smooth", block: "center" });
    setScrollTarget(null);
  }, [tab, controlsLoading, scrollTarget]);

  const runWrite = async (action: () => Promise<void>, undo?: () => Promise<void>) => {
    try {
      setSaving(true);
      setError(null);
      await action();
      if (undo) setUndoFn(() => undo);
      await loadDeviceDetails(selectedDevice);
      showToast(t.savedToast);
    } catch (err) {
      setError(formatUserError(err instanceof Error ? err.message : String(err)));
    } finally {
      setSaving(false);
    }
  };

  const hasSolar = useMemo(
    () => selectedDevice?.features.some((f) => f.id === 0x4303 || f.id === 0x4301) ?? false,
    [selectedDevice]
  );

  const translateBus = (raw: string) => t.busNames[raw] ?? raw;
  const translateKind = (raw: string) => t.deviceKinds[raw] ?? raw;

  // The gesture button is divertable too, but has its own section below. An AI key comes first.
  const isAiKey = (c: ControlInfo) => AI_KEY_CIDS.includes(c.cid);
  const remappable = controls
    .filter((c) => isRemappable(c) && c.cid !== GESTURE_BUTTON_CID)
    .sort((a, b) => Number(isAiKey(b)) - Number(isAiKey(a)));

  const DeviceMap = selectedDevice ? deviceMapFor(selectedDevice.name) : null;
  const remappedCids = new Set(
    Object.entries(profile?.default_settings.remaps ?? {})
      .filter(([, action]) => action.type !== "default")
      .map(([cid]) => Number(cid))
  );
  if (Object.values(profile?.default_settings.gestures ?? {}).some(Boolean)) {
    remappedCids.add(GESTURE_BUTTON_CID);
  }
  const showControl = (cid: number) => {
    setActiveCid(cid);
    document.getElementById(`control-${cid}`)?.scrollIntoView({ behavior: "smooth", block: "center" });
  };

  const AI_ACTIONS: ActionOption[] = AI_ASSISTANTS.map((ai) => ({
    label: `${t.actionOpen} ${ai.name}`,
    value: ai.id,
    action: openUrl(ai.url),
    group: t.aiGroup,
  }));
  const BASIC_ACTIONS: ActionOption[] = [
    { label: t.actionDefault, value: "default", action: { type: "default" } },
    { label: t.actionDisabled, value: "disabled", action: { type: "disabled" } },
    { label: t.actionCopy, value: "copy", action: { type: "key_combo", keys: ["Ctrl", "C"] } },
    { label: t.actionPaste, value: "paste", action: { type: "key_combo", keys: ["Ctrl", "V"] } },
    { label: t.actionUndo, value: "undo", action: { type: "key_combo", keys: ["Ctrl", "Z"] } },
    { label: t.actionBack, value: "back", action: { type: "key_combo", keys: ["Back"] } },
    { label: t.actionForward, value: "forward", action: { type: "key_combo", keys: ["Forward"] } },
    { label: t.actionCloseTab, value: "closetab", action: { type: "key_combo", keys: ["Ctrl", "W"] } },
    { label: t.actionReopenTab, value: "reopentab", action: { type: "key_combo", keys: ["Ctrl", "Shift", "T"] } },
    { label: t.actionPlayPause, value: "playpause", action: { type: "key_combo", keys: ["PlayPause"] } },
    { label: t.actionNextTrack, value: "next", action: { type: "key_combo", keys: ["Next"] } },
    { label: t.actionPrevTrack, value: "prev", action: { type: "key_combo", keys: ["Prev"] } },
    { label: t.actionVolUp, value: "volup", action: { type: "key_combo", keys: ["VolumeUp"] } },
    { label: t.actionVolDown, value: "voldown", action: { type: "key_combo", keys: ["VolumeDown"] } },
    { label: t.actionMute, value: "mute", action: { type: "key_combo", keys: ["Mute"] } },
    { label: t.actionLockScreen, value: "lock", action: { type: "key_combo", keys: ["Super", "L"] } },
    { label: t.actionShowDesktop, value: "desktop", action: { type: "key_combo", keys: ["Super", "D"] } },
    { label: t.actionWorkspaceLeft, value: "wsleft", action: { type: "key_combo", keys: ["Ctrl", "Alt", "Left"] } },
    { label: t.actionWorkspaceRight, value: "wsright", action: { type: "key_combo", keys: ["Ctrl", "Alt", "Right"] } },
  ].map((a) => ({ ...a, group: t.otherActionsGroup }) as ActionOption);
  // Only keyboards and mice of any brand: their helper scrolls. A Logitech control cannot.
  const SCROLL_ACTIONS: ActionOption[] = [
    { label: t.actionScrollUp, value: "scrollup", action: { type: "scroll", amount: 1 } },
    { label: t.actionScrollDown, value: "scrolldown", action: { type: "scroll", amount: -1 } },
  ].map((a) => ({ ...a, group: t.otherActionsGroup }) as ActionOption);
  const CUSTOM_ACTION: ActionOption = {
    label: t.actionCustomCmd,
    value: "custom",
    action: { type: "command", cmd: "" },
    group: t.otherActionsGroup,
  };
  const PRESET_ACTIONS = [...BASIC_ACTIONS, ...AI_ACTIONS];

  const optionsFor = (control: ControlInfo): ActionOption[] =>
    isAiKey(control)
      ? [...AI_ACTIONS, ...BASIC_ACTIONS, CUSTOM_ACTION]
      : [...BASIC_ACTIONS, CUSTOM_ACTION, ...AI_ACTIONS];

  const actionKey = (a?: RemapAction): string => {
    if (!a) return "default";
    const preset = PRESET_ACTIONS.find((p) => sameAction(p.action, a));
    return preset?.value ?? (a.type === "command" ? "custom" : "default");
  };

  return (
    <div className={dark ? "dark" : ""}>
      <div className="h-screen overflow-hidden bg-[#F5F5F7] text-[#1D1D1F] dark:bg-[#161618] dark:text-[#F5F5F7] transition-colors duration-200 flex">
        {/* Fixed Sidebar */}
        <aside className="w-64 h-full shrink-0 border-e border-black/[0.07] dark:border-white/[0.08] bg-white/75 dark:bg-[#1E1E20]/80 backdrop-blur-2xl flex flex-col justify-between p-3.5 select-none">
          <div className="space-y-4">
            <div className="px-2 pt-1 flex items-center justify-between gap-2">
              <span className="text-[15px] font-semibold tracking-tight">{t.appName}</span>
              <div className="flex items-center gap-1">
                <button
                  onClick={() => setLang((l) => (l === "en" ? "ar" : "en"))}
                  className="px-2 py-1 rounded-lg text-[11px] font-semibold text-[#007AFF] dark:text-[#0A84FF] bg-[#007AFF]/10 hover:bg-[#007AFF]/15 transition cursor-pointer"
                >
                  {lang === "en" ? "عربي" : "EN"}
                </button>
                <button
                  onClick={() => setDark((d) => !d)}
                  aria-label="Toggle appearance"
                  className="p-1.5 rounded-lg text-[#6E6E73] dark:text-[#98989D] hover:bg-black/[0.05] dark:hover:bg-white/[0.08] transition cursor-pointer"
                >
                  {dark ? <Sun className="w-4 h-4" /> : <Moon className="w-4 h-4" />}
                </button>
              </div>
            </div>

            <div>
              <div className="px-2.5 pb-1.5 text-[11px] font-semibold text-[#86868B] uppercase tracking-wide">
                {t.devices}
              </div>

              {loading ? (
                <div className="space-y-1.5 px-1">
                  {[1, 2].map((i) => (
                    <div key={i} className="h-12 rounded-xl bg-black/[0.05] dark:bg-white/[0.06] animate-pulse" />
                  ))}
                </div>
              ) : data?.devices.length === 0 ? (
                <div className="px-2.5 py-3 text-[12px] text-[#86868B] leading-relaxed">
                  {t.noDevices}
                </div>
              ) : (
                <div className="space-y-1">
                  {data?.devices.map((dev) => {
                    const active = selectedDevice?.id === dev.id;
                    return (
                      <button
                        key={dev.id}
                        onClick={() => setSelectedId(dev.id)}
                        className={`w-full text-start px-2.5 py-2 rounded-[10px] flex items-center justify-between gap-2 transition cursor-pointer ${
                          active
                            ? "bg-[#007AFF] dark:bg-[#0A84FF] text-white shadow-sm"
                            : "hover:bg-black/[0.05] dark:hover:bg-white/[0.06] text-[#1D1D1F] dark:text-[#F5F5F7]"
                        }`}
                      >
                        <div className="flex items-center gap-2.5 min-w-0">
                          <div
                            className={`w-7 h-7 rounded-lg flex items-center justify-center shrink-0 ${
                              active
                                ? "bg-white/20 text-white"
                                : "bg-black/[0.05] dark:bg-white/[0.08] text-[#6E6E73] dark:text-[#98989D]"
                            }`}
                          >
                            <DeviceIcon device={dev} className="w-4 h-4" />
                          </div>
                          <div className="min-w-0">
                            <div className="text-[13px] font-medium truncate">{shownName(dev, t)}</div>
                            <div
                              className={`text-[11px] truncate ${
                                active ? "text-white/80" : "text-[#86868B]"
                              }`}
                            >
                              {dev.has_battery ? batteryText(dev, t) : translateBus(dev.bus)}
                            </div>
                          </div>
                        </div>
                      </button>
                    );
                  })}
                </div>
              )}
            </div>
          </div>

          <div className="px-2 pt-3 border-t border-black/[0.06] dark:border-white/[0.07] flex items-center justify-between text-[11px] text-[#86868B]">
            <span className="flex items-center gap-1.5">
              <span
                className={`w-2 h-2 rounded-full ${
                  data?.daemon_connected ? "bg-[#34C759] animate-pulse" : "bg-[#007AFF] animate-pulse"
                }`}
              />
              {data?.daemon_connected ? t.daemonActive : t.liveSync}
            </span>
            <button
              onClick={() => void load("manual")}
              disabled={refreshing}
              className="flex items-center gap-1 text-[#007AFF] dark:text-[#0A84FF] font-medium hover:opacity-80 transition cursor-pointer disabled:opacity-40"
            >
              <RefreshCw className={`w-3 h-3 ${refreshing ? "animate-spin" : ""}`} />
              {t.refresh}
            </button>
          </div>
        </aside>

        {/* Scrollable Main Content */}
        <main className="flex-1 min-w-0 h-full overflow-y-auto">
          <div className="max-w-3xl mx-auto px-7 py-6 space-y-6">
            {data && data.conflicts.length > 0 && (
              <div className="px-4 py-3 rounded-xl bg-[#FF9500]/10 border border-[#FF9500]/25 flex items-center gap-3 text-[12.5px] text-[#9A5B00] dark:text-[#FFD60A]">
                <AlertTriangle className="w-4 h-4 shrink-0 text-[#FF9500]" />
                <span>
                  <strong>{data.conflicts.map((c) => c.name).join(", ")}</strong> {t.conflictSuffix}
                </span>
              </div>
            )}

            {data && data.inaccessible.length > 0 && (
              <div className="px-4 py-3 rounded-xl bg-[#FF9500]/10 border border-[#FF9500]/25 flex items-center gap-3 text-[12.5px] text-[#9A5B00] dark:text-[#FFD60A]">
                <AlertTriangle className="w-4 h-4 shrink-0 text-[#FF9500]" />
                <span>
                  <strong>{data.inaccessible.join(", ")}</strong> {t.noAccess}
                </span>
              </div>
            )}

            {data?.input_helper_error && (
              <div className="px-4 py-3 rounded-xl bg-[#FF9500]/10 border border-[#FF9500]/25 flex items-center gap-3 text-[12.5px] text-[#9A5B00] dark:text-[#FFD60A]">
                <AlertTriangle className="w-4 h-4 shrink-0 text-[#FF9500]" />
                <span className="min-w-0">
                  {t.helperDown}{" "}
                  <code dir="ltr" className="font-mono text-[11.5px] break-words">
                    {data.input_helper_error}
                  </code>
                </span>
              </div>
            )}

            {error && (
              <div className="px-4 py-3.5 rounded-2xl bg-[#FF3B30]/10 border border-[#FF3B30]/25 flex items-start justify-between gap-4">
                <div className="space-y-1 min-w-0">
                  <div className="flex items-center gap-2">
                    <span className="text-[13px] font-semibold text-[#FF3B30] dark:text-[#FF453A]">
                      {t.errorTitle}
                    </span>
                    <span
                      dir="ltr"
                      className="text-[10.5px] font-mono font-semibold px-2 py-0.5 rounded-md bg-[#FF3B30]/15 text-[#FF3B30] dark:text-[#FF453A]"
                    >
                      {error.code}
                    </span>
                  </div>
                  <p className="text-[12.5px] text-[#1D1D1F]/80 dark:text-[#F5F5F7]/80">
                    {error.message}
                  </p>
                </div>

                <div className="flex items-center gap-1.5 shrink-0">
                  <button
                    type="button"
                    onClick={() => {
                      void navigator.clipboard.writeText(`[${error.code}] ${error.raw}`);
                      setCopiedError(true);
                      window.setTimeout(() => setCopiedError(false), 1800);
                    }}
                    className="inline-flex items-center gap-1 text-[11.5px] font-medium px-2.5 py-1 rounded-lg bg-white/80 dark:bg-white/10 hover:bg-white dark:hover:bg-white/15 border border-black/[0.08] dark:border-white/[0.1] transition cursor-pointer"
                  >
                    {copiedError ? (
                      <>
                        <Check className="w-3 h-3 text-[#34C759]" /> {t.copiedError}
                      </>
                    ) : (
                      <>
                        <Copy className="w-3 h-3" /> {t.copyError}
                      </>
                    )}
                  </button>
                  <button
                    type="button"
                    onClick={() => setError(null)}
                    aria-label="Dismiss error"
                    className="p-1 rounded-lg text-[#86868B] hover:bg-black/[0.06] dark:hover:bg-white/[0.08] transition cursor-pointer"
                  >
                    <X className="w-3.5 h-3.5" />
                  </button>
                </div>
              </div>
            )}

            {selectedDevice ? (
              <>
                {/* Top Segmented Bar + Undo + Toast */}
                <div className="flex items-center justify-between gap-3">
                  <div className="inline-flex p-0.5 rounded-[9px] bg-black/[0.06] dark:bg-white/[0.08]">
                    <button
                      onClick={() => setTab("settings")}
                      className={`px-3.5 py-1 rounded-[7px] text-[12.5px] font-medium transition cursor-pointer ${
                        tab === "settings"
                          ? "bg-white dark:bg-[#3A3A3C] text-[#1D1D1F] dark:text-white shadow-sm"
                          : "text-[#6E6E73] dark:text-[#98989D]"
                      }`}
                    >
                      {t.overview}
                    </button>
                    {!noButtons && (
                    <button
                      onClick={() => setTab("buttons")}
                      className={`px-3.5 py-1 rounded-[7px] text-[12.5px] font-medium transition cursor-pointer ${
                        tab === "buttons"
                          ? "bg-white dark:bg-[#3A3A3C] text-[#1D1D1F] dark:text-white shadow-sm"
                          : "text-[#6E6E73] dark:text-[#98989D]"
                      }`}
                    >
                      {t.buttonsTab}
                    </button>
                    )}
                    {selectedDevice.has_battery && (
                    <button
                      onClick={() => setTab("battery")}
                      className={`px-3.5 py-1 rounded-[7px] text-[12.5px] font-medium transition cursor-pointer ${
                        tab === "battery"
                          ? "bg-white dark:bg-[#3A3A3C] text-[#1D1D1F] dark:text-white shadow-sm"
                          : "text-[#6E6E73] dark:text-[#98989D]"
                      }`}
                    >
                      {t.historyTab}
                    </button>
                    )}
                    {!otherBrand && (
                    <button
                      onClick={() => setTab("diagnostics")}
                      className={`px-3.5 py-1 rounded-[7px] text-[12.5px] font-medium transition cursor-pointer ${
                        tab === "diagnostics"
                          ? "bg-white dark:bg-[#3A3A3C] text-[#1D1D1F] dark:text-white shadow-sm"
                          : "text-[#6E6E73] dark:text-[#98989D]"
                      }`}
                    >
                      {t.diagnostics}
                    </button>
                    )}
                  </div>

                  <div className="flex items-center gap-2">
                    {toast && (
                      <span className="inline-flex items-center gap-1 text-[12px] font-medium text-[#34C759] dark:text-[#30D158]">
                        <Check className="w-3.5 h-3.5" /> {toast}
                      </span>
                    )}
                    {undoFn && (
                      <button
                        onClick={() => void undoFn().then(() => setUndoFn(null))}
                        disabled={saving}
                        className="inline-flex items-center gap-1 text-[12px] font-medium px-2.5 py-1 rounded-lg bg-black/[0.06] dark:bg-white/[0.08] hover:bg-black/[0.1] dark:hover:bg-white/[0.14] transition cursor-pointer"
                      >
                        <RotateCcw className="w-3 h-3" /> {t.undo}
                      </button>
                    )}
                    {!otherBrand && (
                    <>
                    <button
                      type="button"
                      disabled={saving}
                      onClick={() => {
                        void invoke<string>("backup_device_config", {
                          deviceId: selectedDevice.id,
                        })
                          .then(() => showToast(t.backupSavedToast))
                          .catch((err) =>
                            setError(formatUserError(err instanceof Error ? err.message : String(err)))
                          );
                      }}
                      className="text-[11.5px] font-medium px-2.5 py-1 rounded-lg bg-black/[0.05] dark:bg-white/[0.07] hover:bg-black/[0.09] dark:hover:bg-white/[0.12] transition cursor-pointer disabled:opacity-50"
                    >
                      {t.backupBtn}
                    </button>
                    <button
                      type="button"
                      disabled={saving}
                      onClick={() => {
                        if (!confirmRestore) {
                          setConfirmRestore(true);
                          return;
                        }
                        setConfirmRestore(false);
                        setSaving(true);
                        setUndoFn(null);
                        void invoke("restore_device_backup", { deviceId: selectedDevice.id })
                          .then(() => showToast(t.restoredToast))
                          .catch((err) =>
                            setError(formatUserError(err instanceof Error ? err.message : String(err)))
                          )
                          .finally(() => {
                            setSaving(false);
                            void loadDeviceDetails(selectedDevice);
                          });
                      }}
                      className="text-[11.5px] font-medium px-2.5 py-1 rounded-lg text-[#FF3B30] dark:text-[#FF453A] bg-[#FF3B30]/10 hover:bg-[#FF3B30]/15 transition cursor-pointer disabled:opacity-50"
                    >
                      {confirmRestore ? t.restoreConfirm : t.restoreBtn}
                    </button>
                    </>
                    )}
                  </div>
                </div>

                {tab === "settings" && (
                  <div className="space-y-6 pb-8">
                    {/* Hero Device Card */}
                    <section className="rounded-2xl bg-white dark:bg-[#242426] border border-black/[0.06] dark:border-white/[0.08] p-6 shadow-[0_1px_3px_rgba(0,0,0,0.04)]">
                      <div className="flex flex-col sm:flex-row items-center gap-6">
                        <div className="w-56 shrink-0">
                          {batteryOnly ? (
                            <div className="flex items-center justify-center h-52 text-[#007AFF] dark:text-[#0A84FF]">
                              <DeviceIcon device={selectedDevice} className="w-24 h-24 stroke-[1.25]" />
                            </div>
                          ) : (
                            <DeviceIllustration
                              kind={selectedDevice.kind}
                              name={selectedDevice.name}
                              hasSolar={hasSolar}
                              isCritical={selectedDevice.has_battery && isBatteryCritical(selectedDevice)}
                            />
                          )}
                        </div>

                        <div className="flex-1 min-w-0 space-y-3 text-center sm:text-start">
                          <div>
                            <h1 className="text-[22px] font-semibold tracking-tight">
                              {shownName(selectedDevice, t)}
                            </h1>
                            <div className="mt-1 flex flex-wrap items-center justify-center sm:justify-start gap-2 text-[12.5px] text-[#6E6E73] dark:text-[#98989D]">
                              <span className="inline-flex items-center gap-1">
                                {selectedDevice.bus === "Bluetooth" ? (
                                  <Bluetooth className="w-3.5 h-3.5 text-[#007AFF] dark:text-[#0A84FF]" />
                                ) : (
                                  <Usb className="w-3.5 h-3.5 text-[#34C759]" />
                                )}
                                {translateBus(selectedDevice.bus)}
                              </span>
                              <span>•</span>
                              <span>{translateKind(selectedDevice.kind)}</span>
                              {hasSolar && (
                                <>
                                  <span>•</span>
                                  <span className="inline-flex items-center gap-1 text-[#FF9500] dark:text-[#FF9F0A] font-medium">
                                    <Zap className="w-3.5 h-3.5" /> {t.solar}
                                  </span>
                                </>
                              )}
                            </div>
                          </div>

                          {selectedDevice.has_battery && (
                            <BatteryStatus device={selectedDevice} solar={hasSolar} t={t} />
                          )}
                          {batteryOnly && (
                            <p className="text-[12px] text-[#86868B]">
                              {selectedDevice.has_battery ? t.batteryOnlyNote : t.noBatteryNote}
                            </p>
                          )}
                          {anyBrand && <p className="text-[12px] text-[#86868B]">{t.inputNote}</p>}
                          {hasSolar && data?.daemon_connected && (
                            <LightCheck
                              key={selectedDevice.id}
                              light={lightById[selectedDevice.id] ?? null}
                              batteryLow={isBatteryCritical(selectedDevice)}
                              lang={lang}
                              t={t}
                              reload={() => void load("auto")}
                            />
                          )}
                        </div>
                      </div>
                    </section>

                    {(anyBrand || ratbagOnly) && (
                      <RatbagPanel
                        key={selectedDevice.id}
                        deviceId={selectedDevice.id}
                        saving={saving}
                        t={t}
                        write={(action) => void runWrite(action)}
                      />
                    )}

                    {settings && (
                      <>
                        <TryThis
                          settings={settings}
                          cids={new Set(controls.filter(isRemappable).map((c) => c.cid))}
                          hidden={
                            new Set([
                              ...ideasSeen,
                              ...[...remappedCids].map(String),
                              ...(profile?.app_rules.some((r) => r.settings.dpi != null) ? ["app-speed"] : []),
                              ...(profile?.app_rules.some((r) => r.settings.fn_inverted != null) ? ["app-keys"] : []),
                            ])
                          }
                          t={t}
                          onOpen={(elementId, ideaKey) => {
                            setIdeasSeen((seen) => (seen.includes(ideaKey) ? seen : [...seen, ideaKey]));
                            setScrollTarget(elementId);
                            setTab("buttons");
                          }}
                        />
                        <SettingsPanel
                          key={selectedDevice.id}
                          deviceId={selectedDevice.id}
                          settings={settings}
                          saving={saving}
                          t={t}
                          write={(action, undo) => void runWrite(action, undo)}
                        />
                      </>
                    )}
                  </div>
                )}

                {tab === "buttons" && anyBrand && (
                  <div className="pb-8">
                    <GenericButtons
                      deviceId={selectedDevice.id}
                      // Scrolling right after Default and Turn Off, where it is easy to find
                      options={[...BASIC_ACTIONS.slice(0, 2), ...SCROLL_ACTIONS, ...BASIC_ACTIONS.slice(2), CUSTOM_ACTION, ...AI_ACTIONS]}
                      saving={saving}
                      t={t}
                      write={(action) => void runWrite(action)}
                    />
                  </div>
                )}

                {tab === "buttons" && !anyBrand && (
                  <div className="space-y-6 pb-8">
                    {/* Button & Key Remapping */}
                    <section className="space-y-2">
                      <div>
                        <h2 className="px-1 text-[12px] font-semibold uppercase tracking-wide text-[#86868B]">
                          {t.buttonsTitle}
                        </h2>
                        <p className="px-1 text-[12px] text-[#86868B]">
                          {DeviceMap ? t.buttonsMapHint : t.buttonsSubtitle}
                        </p>
                      </div>
                      {DeviceMap && remappable.length > 0 && (
                        <div dir="ltr" className="sticky top-0 z-20 py-2 bg-[#F5F5F7] dark:bg-[#161618]">
                          <DeviceMap
                            cids={new Set(controls.filter(isRemappable).map((c) => c.cid))}
                            remapped={remappedCids}
                            activeCid={activeCid}
                            onSelect={showControl}
                          />
                        </div>
                      )}
                      <div className="rounded-2xl bg-white dark:bg-[#242426] border border-black/[0.08] dark:border-white/[0.1] divide-y divide-black/[0.06] dark:divide-white/[0.08]">
                        {controlsLoading ? (
                          <div className="p-4 space-y-2.5">
                            {[1, 2, 3].map((i) => (
                              <div key={i} className="h-9 rounded-lg bg-black/[0.05] dark:bg-white/[0.06] animate-pulse" />
                            ))}
                          </div>
                        ) : remappable.length === 0 ? (
                          <div className="p-4 text-[13px] text-[#86868B]">{t.noControls}</div>
                        ) : (
                          remappable.map((ctrl) => {
                            const savedAction = profile?.default_settings.remaps[ctrl.cid];
                            const currentVal =
                              customCmdCid === ctrl.cid ? "custom" : actionKey(savedAction);
                            return (
                              <div
                                key={ctrl.cid}
                                id={`control-${ctrl.cid}`}
                                onMouseEnter={() => setActiveCid(ctrl.cid)}
                                className={`px-4 py-3 space-y-2.5 transition-colors first:rounded-t-2xl last:rounded-b-2xl ${
                                  activeCid === ctrl.cid ? "bg-[#007AFF]/[0.07] dark:bg-[#0A84FF]/[0.14]" : ""
                                }`}
                              >
                                <div className="flex items-center gap-3.5">
                                  <KeyCap cid={ctrl.cid} fKey={ctrl.f_key} active={activeCid === ctrl.cid} />
                                  <div className="min-w-0 flex-1">
                                    <div className="text-[13.5px] font-medium truncate">
                                      {controlName(ctrl.cid, t.controlLabel)}
                                    </div>
                                    {isAiKey(ctrl) && currentVal !== "custom" && (
                                      <div className="text-[12px] text-[#86868B]">{t.aiKeyHint}</div>
                                    )}
                                    {currentVal === "default" && t.defaultActions[ctrl.cid] && (
                                      <div className="text-[12px] text-[#86868B]">
                                        {t.defaultPrefix} {t.defaultActions[ctrl.cid]}
                                      </div>
                                    )}
                                    {currentVal === "custom" && savedAction?.type === "command" && (
                                      <div className="text-[11px] text-[#86868B] truncate" dir="ltr">
                                        {savedAction.cmd}
                                      </div>
                                    )}
                                  </div>
                                  <ActionMenu
                                    value={currentVal}
                                    disabled={saving}
                                    options={optionsFor(ctrl)}
                                    onSelect={(val) => {
                                      if (val === "custom") {
                                        setCustomCmdCid(ctrl.cid);
                                        setCustomCmdText(
                                          savedAction?.type === "command" ? savedAction.cmd : ""
                                        );
                                        return;
                                      }
                                      setCustomCmdCid(null);
                                      const chosen = PRESET_ACTIONS.find((p) => p.value === val);
                                      if (!chosen) return;
                                      void runWrite(() =>
                                        invoke("set_control_remap", {
                                          deviceId: selectedDevice.id,
                                          cid: ctrl.cid,
                                          action: chosen.action,
                                        })
                                      );
                                    }}
                                  />
                                </div>

                                {customCmdCid === ctrl.cid && (
                                  <div className="flex gap-2 pt-1">
                                    <input
                                      type="text"
                                      dir="ltr"
                                      value={customCmdText}
                                      onChange={(e) => setCustomCmdText(e.target.value)}
                                      placeholder={t.customCmdPlaceholder}
                                      className="flex-1 text-[12.5px] px-3 py-1.5 rounded-lg bg-black/[0.04] dark:bg-white/[0.06] border border-black/[0.1] dark:border-white/[0.12] outline-none"
                                    />
                                    <button
                                      type="button"
                                      onClick={() => {
                                        const cmd = customCmdText.trim();
                                        if (!cmd) return;
                                        setCustomCmdCid(null);
                                        void runWrite(() =>
                                          invoke("set_control_remap", {
                                            deviceId: selectedDevice.id,
                                            cid: ctrl.cid,
                                            action: { type: "command", cmd },
                                          })
                                        );
                                      }}
                                      className="px-3 py-1.5 rounded-lg bg-[#007AFF] text-white text-[12px] font-medium cursor-pointer"
                                    >
                                      {t.saveCmd}
                                    </button>
                                  </div>
                                )}
                              </div>
                            );
                          })
                        )}
                      </div>
                    </section>

                    {/* 4-Way Gesture Button (when mouse has Gesture Button CID 195) */}
                    {controls.some((c) => c.cid === GESTURE_BUTTON_CID) && (
                      <section
                        id={`control-${GESTURE_BUTTON_CID}`}
                        onMouseEnter={() => setActiveCid(GESTURE_BUTTON_CID)}
                        className="space-y-2"
                      >
                        <div>
                          <h2 className="px-1 text-[12px] font-semibold uppercase tracking-wide text-[#86868B]">
                            {t.gesturesTitle}
                          </h2>
                          <p className="px-1 text-[12px] text-[#86868B]">{t.gesturesSubtitle}</p>
                        </div>
                        <div className="rounded-2xl bg-white dark:bg-[#242426] border border-black/[0.08] dark:border-white/[0.1] divide-y divide-black/[0.06] dark:divide-white/[0.08]">
                          {(
                            [
                              { key: "tap", label: t.gestureTap },
                              { key: "up", label: t.gestureUp },
                              { key: "down", label: t.gestureDown },
                              { key: "left", label: t.gestureLeft },
                              { key: "right", label: t.gestureRight },
                            ] as { key: keyof GestureMappings; label: string }[]
                          ).map((dir) => {
                            const currentVal = actionKey(
                              profile?.default_settings.gestures?.[dir.key] ?? undefined
                            );
                            return (
                              <div
                                key={dir.key}
                                className="px-4 py-3 flex items-center justify-between gap-4"
                              >
                                <div className="text-[13.5px] font-medium">{dir.label}</div>
                                <ActionMenu
                                  value={currentVal}
                                  disabled={saving}
                                  options={PRESET_ACTIONS}
                                  onSelect={(val) => {
                                    const chosen = PRESET_ACTIONS.find((p) => p.value === val);
                                    if (!chosen) return;
                                    const nextGestures: GestureMappings = {
                                      ...(profile?.default_settings.gestures ?? {}),
                                      [dir.key]:
                                        chosen.action.type === "default" ? null : chosen.action,
                                    };
                                    void runWrite(() =>
                                      invoke("set_gesture_mappings", {
                                        deviceId: selectedDevice.id,
                                        gestures: nextGestures,
                                      })
                                    );
                                  }}
                                />
                              </div>
                            );
                          })}
                        </div>
                      </section>
                    )}

                    {settings && (
                      <PerAppRules
                        key={selectedDevice.id}
                        deviceName={selectedDevice.name}
                        settings={settings}
                        rules={profile?.app_rules ?? []}
                        daemonConnected={data?.daemon_connected ?? false}
                        saving={saving}
                        t={t}
                        save={(action) => void runWrite(async () => void (await action()))}
                      />
                    )}
                  </div>
                )}

                {tab === "battery" && selectedDevice.has_battery && (
                  <BatteryHistory
                    key={selectedDevice.id}
                    device={selectedDevice}
                    solar={hasSolar}
                    daemonConnected={data?.daemon_connected ?? false}
                    refreshKey={data}
                    lang={lang}
                    t={t}
                  />
                )}

                {tab === "diagnostics" && (
                  <section className="rounded-2xl bg-white dark:bg-[#242426] border border-black/[0.08] dark:border-white/[0.1] overflow-hidden mb-6">
                    <div className="px-4 py-3 border-b border-black/[0.07] dark:border-white/[0.08] flex items-center justify-between text-[12px] text-[#86868B]">
                      <span dir="ltr">
                        HID++ {selectedDevice.protocol} • {selectedDevice.path}
                      </span>
                      <span>
                        {selectedDevice.features.length} {t.featuresReported}
                      </span>
                    </div>
                    <table className="w-full table-fixed text-start text-[12.5px] border-collapse">
                      <thead className="bg-black/[0.03] dark:bg-white/[0.04] text-[#86868B] text-[11px] uppercase border-b border-black/[0.06] dark:border-white/[0.08]">
                        <tr>
                          <th className="w-20 py-2.5 px-4 font-semibold text-start">{t.colIndex}</th>
                          <th className="py-2.5 px-4 font-semibold text-start">{t.colFeature}</th>
                          <th className="w-24 py-2.5 px-4 font-semibold text-start">{t.colVersion}</th>
                          <th className="w-36 py-2.5 px-4 font-semibold text-start">{t.colVisibility}</th>
                        </tr>
                      </thead>
                      <tbody className="divide-y divide-black/[0.05] dark:divide-white/[0.06]">
                        {selectedDevice.features.map((f) => (
                          <tr key={f.index} className="hover:bg-black/[0.02] dark:hover:bg-white/[0.02]">
                            <td className="py-2.5 px-4 font-mono tabular-nums text-[#86868B]">
                              #{f.index}
                            </td>
                            <td className="py-2.5 px-4 font-medium truncate">{f.name}</td>
                            <td className="py-2.5 px-4 tabular-nums">
                              v{f.version}
                            </td>
                            <td className="py-2.5 px-4 text-[#86868B] truncate">
                              {[
                                f.hidden && "hidden",
                                f.obsolete && "obsolete",
                                f.engineering && "engineering",
                              ]
                                .filter(Boolean)
                                .join(", ") || t.visibilityPublic}
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </section>
                )}
              </>
            ) : (
              <div className="h-80 flex items-center justify-center text-[13.5px] text-[#86868B]">
                {t.selectDevice}
              </div>
            )}
          </div>
        </main>
      </div>
    </div>
  );
}
