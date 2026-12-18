import type { ReactNode } from "react";

/** A mouse drawing on its glow. */
function MouseFrame({ glowColor, viewBox, children }: { glowColor: string; viewBox: string; children: ReactNode }) {
  return (
    <div className="relative flex items-center justify-center w-full h-52 select-none">
      <div
        className="absolute w-52 h-52 rounded-full blur-3xl animate-aura pointer-events-none"
        style={{ background: glowColor }}
      />
      <svg viewBox={viewBox} className="relative h-48 drop-shadow-[0_18px_32px_rgba(0,0,0,0.5)]" fill="none">
        {children}
      </svg>
    </div>
  );
}

interface Props {
  kind: string;
  name: string;
  hasSolar?: boolean;
  isCritical?: boolean;
}

export function DeviceIllustration({ kind, name, hasSolar, isCritical }: Props) {
  const isKeyboard =
    kind.toLowerCase().includes("keyboard") ||
    name.toLowerCase().includes("solar") ||
    name.toLowerCase().includes("k980");

  const glowColor = isCritical
    ? "rgba(244, 63, 94, 0.35)"
    : hasSolar
      ? "rgba(245, 158, 11, 0.28)"
      : "rgba(34, 211, 238, 0.28)";

  if (isKeyboard) {
    return (
      <div className="relative flex items-center justify-center w-full h-52 select-none">
        <div
          className="absolute w-72 h-36 rounded-full blur-3xl animate-aura pointer-events-none"
          style={{ background: glowColor }}
        />
        <svg
          viewBox="0 0 360 150"
          className="relative w-80 max-w-full drop-shadow-[0_18px_32px_rgba(0,0,0,0.45)]"
          fill="none"
        >
          {/* Outer sleek chassis */}
          <rect
            x="14"
            y="18"
            width="332"
            height="114"
            rx="14"
            className="fill-slate-900 dark:fill-slate-900/95 stroke-slate-600/70"
            strokeWidth="1.5"
          />
          {/* Solar panel strip on top bezel */}
          <defs>
            <linearGradient id="solarGrad" x1="0" y1="0" x2="1" y2="0">
              <stop offset="0%" stopColor="#1e293b" />
              <stop offset="50%" stopColor="#334155" />
              <stop offset="100%" stopColor="#1e293b" />
            </linearGradient>
          </defs>
          <rect
            x="24"
            y="24"
            width="312"
            height="13"
            rx="4"
            fill="url(#solarGrad)"
            className={hasSolar ? "stroke-amber-400/60" : "stroke-slate-700"}
            strokeWidth="1"
          />
          {hasSolar && (
            <rect
              x="26"
              y="26"
              width="308"
              height="9"
              rx="3"
              className="fill-amber-400/20"
            />
          )}
          {/* Easy-switch indicator dots */}
          <circle cx="298" cy="30.5" r="2" className="fill-cyan-400" />
          <circle cx="308" cy="30.5" r="2" className="fill-slate-500" />
          <circle cx="318" cy="30.5" r="2" className="fill-slate-500" />

          {/* Keycap rows */}
          {[46, 62, 78, 94].map((y, rowIdx) =>
            Array.from({ length: 14 }).map((_, colIdx) => (
              <rect
                key={`${rowIdx}-${colIdx}`}
                x={26 + colIdx * 22}
                y={y}
                width="18"
                height="12"
                rx="2.5"
                className="fill-slate-800 stroke-slate-700/80"
                strokeWidth="0.8"
              />
            ))
          )}
          {/* Bottom row with spacebar */}
          <rect x="26" y="110" width="24" height="12" rx="2.5" className="fill-slate-800 stroke-slate-700/80" strokeWidth="0.8" />
          <rect x="54" y="110" width="24" height="12" rx="2.5" className="fill-slate-800 stroke-slate-700/80" strokeWidth="0.8" />
          <rect x="82" y="110" width="128" height="12" rx="3" className="fill-slate-800 stroke-cyan-500/30" strokeWidth="0.9" />
          <rect x="214" y="110" width="24" height="12" rx="2.5" className="fill-slate-800 stroke-slate-700/80" strokeWidth="0.8" />
          <rect x="242" y="110" width="24" height="12" rx="2.5" className="fill-slate-800 stroke-slate-700/80" strokeWidth="0.8" />
          <rect x="270" y="110" width="60" height="12" rx="2.5" className="fill-slate-800 stroke-slate-700/80" strokeWidth="0.8" />
        </svg>
      </div>
    );
  }

  // MX Vertical from above, as in a photo of one: a teardrop with the silver top ridge, the cursor
  // speed button on it, and the scroll wheel beside it
  if (/mx vertical/i.test(name)) {
    return (
      <MouseFrame glowColor={glowColor} viewBox="10 4 170 196">
        <path
          d="M78 12.5L88.6 14.5C113 22.7 139.7 47.5 148 83.8C154.6 116.8 146.3 159.7 123.2 181.1C106.7 194.3 73.7 191 52.3 177.8C34.1 164.6 27.5 138.2 31.7 116.8C35.8 93.7 52.3 72.2 68 62.3L68 19.4C68 14.5 72 12.5 78 12.5Z"
          className="fill-slate-900 stroke-slate-600/80"
          strokeWidth="1.8"
        />
        {/* Left and right button */}
        <path d="M103 22C112 34 116 50 117.5 75L131 77" className="stroke-slate-700/90" strokeWidth="1.3" />
        <path d="M127 38C136 56 141 76 140 92C136 96 129 95 126 91" className="stroke-slate-700/90" strokeWidth="1.3" />
        {/* Contours of the thumb side */}
        <path d="M78 88Q70 112 36 126M84 90Q78 132 48 168M90 90Q90 150 72 188" className="stroke-slate-800" strokeWidth="1.5" />
        {/* Back and forward buttons, beside the ridge */}
        <rect x="64.5" y="50" width="4" height="27" rx="2" className="fill-slate-600" />
        <rect x="106" y="32" width="10" height="21" rx="5" className="fill-slate-700 stroke-cyan-400/70" strokeWidth="1.5" />
        <path
          d="M68 18C68 14 71 13 75 13L84 13.5C87 14 88 16 88.5 19L92 74C92.5 80 88 85 82 85L76 84C72 83 71 80 71 77Z"
          className="fill-slate-500 stroke-slate-400"
          strokeWidth="1"
        />
        {/* Cursor speed button */}
        <rect x="74" y="63" width="10.5" height="16" rx="5" className="fill-slate-600 stroke-slate-400" strokeWidth="1" />
      </MouseFrame>
    );
  }

  // Marble Mouse (it calls itself "Logitech USB Trackball") from above, traced from a photo of one:
  // the red ball high up, and on either side a big button with a small one on its inner edge
  if (/marble|usb trackball/i.test(name)) {
    // The left buttons; the right ones are their mirror image
    const buttons = (
      <>
        <path
          d="M14.5 55.6C16.1 55.8 19.2 58.8 20.5 61.7C21.8 64.6 21.9 69.2 22.2 73.2C22.5 77.3 22.3 81.7 22.4 86C22.5 90.3 22.6 94.5 22.6 98.8C22.6 103.1 23.2 108 22.6 111.6C22 115.2 20.3 118.7 19.2 120.4C18.1 122.1 17.3 121.9 16 121.7C14.8 121.5 13.2 121.2 11.7 119C10.2 116.8 8.2 112.6 7 108.7C5.8 104.8 5 99.9 4.7 95.6C4.4 91.3 4.5 87.1 4.9 82.8C5.3 78.5 6 73.7 7 70C8 66.3 9.4 62.8 10.7 60.4C11.9 58 12.9 55.4 14.5 55.6Z"
          className="fill-slate-600 stroke-slate-500"
          strokeWidth="1"
        />
        <path
          d="M21.5 83.9C20.9 83.4 19.5 87.1 18.8 89.2C18.1 91.3 17.5 94 17.3 96.4C17.1 98.8 17.2 101.4 17.5 103.6C17.8 105.8 18.3 108 19 109.7C19.7 111.4 21.3 114.5 21.8 113.7C22.3 113 22.1 108.8 22.2 105.2C22.3 101.7 22.3 96 22.2 92.4C22.1 88.9 22.1 84.4 21.5 83.9Z"
          className="fill-slate-500 stroke-slate-400/70"
          strokeWidth="0.8"
        />
      </>
    );
    return (
      <MouseFrame glowColor={glowColor} viewBox="-12 8 113.4 184">
        <defs>
          {/* What shows of the ball: the body covers its lower edge */}
          <clipPath id="marbleWell">
            <path d="M19.8 28.1H69.6V66Q44.7 72 19.8 66Z" />
          </clipPath>
        </defs>
        <path
          d="M44.7 17.8C49.6 17.8 55.7 18.6 59.4 20.4C63.1 22.2 64.7 25.7 66.9 28.4C69.1 31.1 70.7 33.7 72.4 36.4C74.1 39.1 75.6 41.7 77 44.4C78.4 47.1 79.5 49.7 80.7 52.4C81.9 55.1 83 57.7 84 60.4C85 63.1 85.8 65.7 86.5 68.4C87.2 71.1 87.7 73.7 88.2 76.4C88.7 79.1 89.1 81.7 89.3 84.4C89.5 87.1 89.5 89.7 89.4 92.4C89.3 95.1 89 97.7 88.7 100.4C88.4 103.1 88 105.7 87.4 108.4C86.9 111.1 86.1 113.7 85.4 116.4C84.7 119.1 83.8 121.7 83 124.4C82.2 127.1 81.3 129.7 80.5 132.4C79.7 135.1 78.9 137.7 78.1 140.4C77.3 143.1 76.4 145.7 75.5 148.4C74.6 151.1 73.7 153.7 72.7 156.4C71.7 159.1 70.7 161.7 69.4 164.4C68.1 167.1 67 169.7 65.1 172.4C63.2 175.1 60.4 178.4 57.8 180.4C55.2 182.4 51.9 183.7 49.7 184.4C47.5 185.1 46.4 184.7 44.7 184.7C43.1 184.7 42 185.1 39.8 184.4C37.6 183.7 34.3 182.4 31.7 180.4C29.1 178.4 26.2 175.1 24.3 172.4C22.4 169.7 21.4 167.1 20.1 164.4C18.8 161.7 17.7 159.1 16.7 156.4C15.7 153.7 14.8 151.1 13.9 148.4C13 145.7 12.2 143.1 11.4 140.4C10.6 137.7 9.8 135.1 9 132.4C8.2 129.7 7.2 127.1 6.4 124.4C5.6 121.7 4.7 119.1 4 116.4C3.3 113.7 2.5 111.1 2 108.4C1.5 105.7 1 103.1 0.7 100.4C0.4 97.7 0.1 95.1 0 92.4C-0.1 89.7 0 87.1 0.2 84.4C0.4 81.7 0.7 79.1 1.2 76.4C1.7 73.7 2.3 71.1 3 68.4C3.7 65.7 4.5 63.1 5.4 60.4C6.4 57.7 7.5 55.1 8.7 52.4C9.9 49.7 11.1 47.1 12.5 44.4C13.9 41.7 15.3 39.1 17 36.4C18.7 33.7 20.4 31.1 22.6 28.4C24.8 25.7 26.3 22.2 30 20.4C33.7 18.6 39.8 17.8 44.7 17.8Z"
          className="fill-slate-900 stroke-slate-600/80"
          strokeWidth="1.8"
        />
        {/* The raised middle, from the ball down */}
        <path d="M29.6 69.7C32 89.2 30.1 114.8 33.9 138M59.8 69.7C57.4 89.2 59.4 114.8 55.5 138" className="stroke-slate-700/90" strokeWidth="1.3" />
        {buttons}
        <g transform="matrix(-1 0 0 1 89.4 0)">{buttons}</g>
        <g clipPath="url(#marbleWell)">
          <circle cx="44.7" cy="53" r="22.9" className="fill-slate-950" />
          <circle cx="44.7" cy="53" r="21.4" className="fill-slate-700 stroke-cyan-400/70" strokeWidth="1.5" />
        </g>
        <path d="M21.8 66Q44.7 72 67.6 66" className="stroke-slate-600/80" strokeWidth="1.3" />
      </MouseFrame>
    );
  }

  // Ergonomic MX Master style mouse illustration
  return (
    <MouseFrame glowColor={glowColor} viewBox="0 0 180 200">
      {/* Thumb rest wing */}
      <path
        d="M42 95 C26 105, 22 138, 38 158 C46 168, 56 170, 62 162 Z"
        className="fill-slate-800/95 stroke-slate-600/70"
        strokeWidth="1.5"
      />
      {/* Main mouse body */}
      <path
        d="M90 16 C125 16, 144 46, 144 96 C144 148, 126 184, 90 184 C54 184, 42 150, 42 96 C42 46, 56 16, 90 16 Z"
        className="fill-slate-900 stroke-slate-600/80"
        strokeWidth="1.8"
      />
      {/* Left/Right click split */}
      <path
        d="M90 16 L90 74 M44 76 Q90 82 142 76"
        className="stroke-slate-700/90"
        strokeWidth="1.3"
      />
      {/* MagSpeed scroll wheel */}
      <rect
        x="83"
        y="34"
        width="14"
        height="28"
        rx="7"
        className="fill-slate-700 stroke-cyan-400/70"
        strokeWidth="1.5"
      />
      {/* Mode shift button */}
      <rect
        x="86"
        y="67"
        width="8"
        height="10"
        rx="3"
        className="fill-slate-700 stroke-slate-500"
        strokeWidth="1"
      />
      {/* Thumb wheel accent */}
      <rect
        x="39"
        y="96"
        width="7"
        height="20"
        rx="3.5"
        className="fill-cyan-500/30 stroke-cyan-400/70"
        strokeWidth="1.2"
      />
      {/* Side buttons */}
      <rect
        x="43"
        y="122"
        width="4"
        height="11"
        rx="2"
        className="fill-slate-600"
      />
      <rect
        x="43"
        y="136"
        width="4"
        height="11"
        rx="2"
        className="fill-slate-600"
      />
    </MouseFrame>
  );
}
