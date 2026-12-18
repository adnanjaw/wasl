import {
  BatteryCharging,
  BatteryFull,
  BatteryLow,
  BatteryMedium,
  BatteryWarning,
} from "lucide-react";
import type { DeviceView } from "../types";
import type { TRANSLATIONS } from "../i18n";

type Texts = (typeof TRANSLATIONS)["en" | "ar"];

/** Roughly how full each step is, for devices that report steps instead of a percentage. */
const LEVEL_FILL: Record<string, number> = { Full: 100, Good: 60, Low: 25, Critical: 8 };

/** A device of another brand: Wasl only knows its battery, which Linux reports. */
export const isBatteryOnly = (d: DeviceView) => d.id.startsWith("bluetooth:");

/** A keyboard or mouse of any brand: keys and buttons can be remapped, through the root helper. */
export const isInputDevice = (d: DeviceView) => d.id.startsWith("input:");

/** A gaming mouse only ratbagd knows: its own settings, but no keys to remap. */
export const isRatbagDevice = (d: DeviceView) => d.id.startsWith("ratbag:");

/** Not a Logitech HID++ device: no HID++ settings, controls or backup to read from it. */
export const isOtherBrand = (d: DeviceView) => isBatteryOnly(d) || isInputDevice(d) || isRatbagDevice(d);

/** Devices that call themselves something else than the name they are sold under. Only shown: the
 *  name they report stays the key of their settings, battery history and per-app rules. */
const PRODUCT_NAMES: Record<string, string> = {
  // The Marble Mouse (USB 046d:c408) says what it is, not its name
  "Logitech USB Trackball": "Logitech Marble Mouse",
  "MX Vertical Advanced Ergonomic Mouse": "Logitech MX Vertical",
};

/** The name to show: a laptop keyboard calls itself "AT Translated Set 2 keyboard". */
export const shownName = (d: DeviceView, t: Texts) =>
  isInputDevice(d) && d.bus === "Built-in" && d.kind === "Keyboard"
    ? t.builtinKeyboard
    : (PRODUCT_NAMES[d.name] ?? d.name);

const isCharging = (d: DeviceView) => /^(slow )?charging$/i.test(d.charging_status);

/** 0-100, or null: many devices do not know their level while they charge. */
function fillOf(d: DeviceView): number | null {
  return d.battery_percent >= 0 ? d.battery_percent : (LEVEL_FILL[d.battery_level] ?? null);
}

export const isBatteryCritical = (d: DeviceView) => !isCharging(d) && (fillOf(d) ?? 100) <= 15;

/** Short text: "80%", "Full" or, when the level is unknown, what it is doing ("Charging"). */
export function batteryText(d: DeviceView, t: Texts): string {
  const charging = t.chargingStates[d.charging_status] ?? d.charging_status;
  const level =
    d.battery_percent >= 0 ? `${d.battery_percent}%` : (t.batteryLevels[d.battery_level] ?? "");
  if (!level) return charging;
  return isCharging(d) ? `${level} • ${charging}` : level;
}

export function BatteryStatus({ device, solar, t }: { device: DeviceView; solar: boolean; t: Texts }) {
  const charging = isCharging(device);
  const fill = fillOf(device);
  const level = fill ?? 100;

  const tone =
    charging || level > 35
      ? { text: "text-[#34C759] dark:text-[#30D158]", bar: "bg-[#34C759] dark:bg-[#30D158]" }
      : level > 15
        ? { text: "text-[#FF9500] dark:text-[#FF9F0A]", bar: "bg-[#FF9500] dark:bg-[#FF9F0A]" }
        : { text: "text-[#FF3B30] dark:text-[#FF453A]", bar: "bg-[#FF3B30] dark:bg-[#FF453A]" };
  const Icon = charging
    ? BatteryCharging
    : level <= 15
      ? BatteryWarning
      : level <= 35
        ? BatteryLow
        : level <= 75
          ? BatteryMedium
          : BatteryFull;

  return (
    <div className="pt-1 space-y-2">
      <div className="flex items-center justify-between text-[13px]">
        <span className="inline-flex items-center gap-1.5 font-medium">
          <Icon className={`w-4 h-4 ${tone.text}`} />
          {t.battery}
        </span>
        <span className={`font-semibold ${tone.text}`}>{batteryText(device, t)}</span>
      </div>
      <div className="h-2 w-full rounded-full bg-black/[0.06] dark:bg-white/[0.1] overflow-hidden flex justify-start">
        <div
          className={`h-full rounded-full ${tone.bar} transition-all duration-500 ${charging ? "animate-pulse" : ""} ${
            fill === null ? "opacity-50" : ""
          }`}
          style={{ width: `${Math.max(4, Math.min(100, level))}%` }}
        />
      </div>
      {/* A solar device says "discharging" even in the sun; its light check tells more */}
      {!charging && !solar && (
        <div className="text-[11.5px] text-[#86868B]">
          {t.chargingStates[device.charging_status] ?? device.charging_status}
        </div>
      )}
    </div>
  );
}
