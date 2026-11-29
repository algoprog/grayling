// One family of icons: 24 × 24, a line of 1.75, round ends, drawn simply. Decorative: the words beside them say the same.
import type { ComponentChildren } from 'preact';

const P: Record<string, ComponentChildren> = {
  // pages
  general: (
    <>
      <path d="M4 7h9M17 7h3M4 17h3M11 17h9" />
      <circle cx="15" cy="7" r="2" />
      <circle cx="9" cy="17" r="2" />
    </>
  ),
  suggestions: (
    <>
      <path d="M5 5v14" />
      <path d="M9 9h3.5M9 12h6M9 15h2.5" />
      <path d="M17.5 5.5c1.2.7 1.2 12.3 0 13" />
    </>
  ),
  programs: (
    <>
      <rect x="4" y="5" width="16" height="14" rx="2.5" />
      <path d="M4 9.5h16M7.5 7.25h.01M10 7.25h.01" />
    </>
  ),
  learning: (
    <>
      <path d="M12 7.2C10.2 5.8 7.6 5.3 4.5 5.7v11.6c3.1-.4 5.7.1 7.5 1.5 1.8-1.4 4.4-1.9 7.5-1.5V5.7c-3.1-.4-5.7.1-7.5 1.5Z" />
      <path d="M12 7.2v11.6" />
    </>
  ),
  model: (
    <>
      <rect x="6.5" y="6.5" width="11" height="11" rx="2.5" />
      <path d="M10 3.5v3M14 3.5v3M10 17.5v3M14 17.5v3M3.5 10h3M3.5 14h3M17.5 10h3M17.5 14h3" />
      <rect x="9.75" y="9.75" width="4.5" height="4.5" rx="1" />
    </>
  ),
  about: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 11v5.2M12 7.9v.01" />
    </>
  ),
  // the welcome
  reads: (
    <>
      <rect x="3.5" y="6" width="17" height="12" rx="2.5" />
      <path d="M7.5 10v4M10.5 12h5" />
    </>
  ),
  offline: (
    <>
      <path d="M5.5 9.3A10 10 0 0 1 18.5 9.3M8.4 12.4a6 6 0 0 1 7.2 0M11 15.5a2 2 0 0 1 2 0" />
      <path d="M4 4l16 16" />
    </>
  ),
  switch: (
    <>
      <rect x="3.5" y="8" width="17" height="8" rx="4" />
      <circle cx="16.5" cy="12" r="1.9" />
    </>
  ),
  lock: (
    <>
      <rect x="5.5" y="10.5" width="13" height="9" rx="2.2" />
      <path d="M8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5" />
    </>
  ),
  // actions
  check: <path d="m5.5 12.5 4.2 4.2 8.8-9.4" />,
  warn: (
    <>
      <path d="M12 4 3.5 19h17L12 4Z" />
      <path d="M12 10v4M12 16.8v.01" />
    </>
  ),
  error: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="m9 9 6 6M15 9l-6 6" />
    </>
  ),
  info: (
    <>
      <circle cx="12" cy="12" r="8.5" />
      <path d="M12 11v5M12 8v.01" />
    </>
  ),
  download: <path d="M12 4v11M7.5 10.5 12 15l4.5-4.5M5 19.5h14" />,
  trash: <path d="M5 7h14M10 7V5h4v2M7 7l.8 12h8.4L17 7M10.5 10.5v5.5M13.5 10.5v5.5" />,
  search: (
    <>
      <circle cx="11" cy="11" r="6" />
      <path d="m20 20-4.5-4.5" />
    </>
  ),
  plus: <path d="M12 5v14M5 12h14" />,
  close: <path d="m6 6 12 12M18 6 6 18" />,
  chevron: <path d="m9 6 6 6-6 6" />,
  down: <path d="m6 9.5 6 6 6-6" />,
  back: <path d="M15 5l-7 7 7 7" />,
  pause: <path d="M9 6v12M15 6v12" />,
  play: <path d="M8 5.5v13l10-6.5-10-6.5Z" />,
  stop: <rect x="6.5" y="6.5" width="11" height="11" rx="2" />,
  refresh: <path d="M19 12a7 7 0 1 1-2.2-5.1M19 4.5v4h-4" />,
  external: <path d="M10 6H6.5A1.5 1.5 0 0 0 5 7.5v10A1.5 1.5 0 0 0 6.5 19h10a1.5 1.5 0 0 0 1.5-1.5V14M13 5h6v6M19 5l-8 8" />,
  power: <path d="M12 4v8M7.2 7.2a7.5 7.5 0 1 0 9.6 0" />,
};

export type IconName = keyof typeof P;

export function Icon({ name, size = 20, class: cls }: { name: IconName; size?: number; class?: string }) {
  return (
    <svg class={'icon' + (cls ? ' ' + cls : '')} style={{ width: `${Number(size) / 14}rem`, height: `${Number(size) / 14}rem` }} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">
      {P[name]}
    </svg>
  );
}

/** The app's icon (brand/icon.svg): a text cursor with a small grey fish ahead of it. */
export function Logo({ size = 64 }: { size?: number }) {
  return (
    <svg class="logo" width={size} height={size} viewBox="0 0 64 64" aria-hidden="true" focusable="false">
      <defs>
        <linearGradient id="logo-bg" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stop-color="#1d2730" />
          <stop offset="1" stop-color="#0c1115" />
        </linearGradient>
      </defs>
      <rect width="64" height="64" rx="14.5" fill="url(#logo-bg)" />
      <g transform="translate(0.2 0.6) scale(0.97)">
        <rect x="9" y="14.5" width="4.2" height="37" rx="2.1" fill="#2dd4bf" />
        <g fill="#b7c3cd">
          <path d="M26 37.4 C33 26.8 47.2 25.4 58.6 35 C49.6 45 33.8 46.8 26 37.4 Z" />
          <path d="M27.8 37.2 L16.6 27.2 C19.2 33.4 19.2 41.2 16.6 47.4 Z" />
          <path d="M30.2 30.9 C28.6 20.4 36.8 12.4 50.2 14.6 C46.6 18.6 46.8 24 49.2 28.4 C42.8 26.1 36 27 30.2 30.9 Z" />
          <path d="M38.8 44.4 C39.8 48.2 43.4 50.8 47.4 50.6 C46 48.6 45.8 45.8 46.4 43.2 Z" />
        </g>
        <g stroke="#111920" stroke-width="1.7" stroke-linecap="round" fill="none" opacity="0.55">
          <path d="M35.6 26.4 C35.4 22.2 37 19 39.8 16.6" />
          <path d="M40.8 25.4 C40.6 21.6 42 18.6 44.6 16" />
        </g>
        <circle cx="51.4" cy="33.6" r="1.9" fill="#111920" />
      </g>
    </svg>
  );
}

/** The fish alone, in the colours of the text around it (the small mark of the sidebar). */
export function Mark({ size = 22 }: { size?: number }) {
  return (
    <svg class="mark" width={size} height={size * 0.8} viewBox="6 10 56 45" aria-hidden="true" focusable="false">
      <rect x="9" y="14.5" width="4.2" height="37" rx="2.1" fill="var(--accent)" />
      <g fill="var(--fish)">
        <path d="M26 37.4 C33 26.8 47.2 25.4 58.6 35 C49.6 45 33.8 46.8 26 37.4 Z" />
        <path d="M27.8 37.2 L16.6 27.2 C19.2 33.4 19.2 41.2 16.6 47.4 Z" />
        <path d="M30.2 30.9 C28.6 20.4 36.8 12.4 50.2 14.6 C46.6 18.6 46.8 24 49.2 28.4 C42.8 26.1 36 27 30.2 30.9 Z" />
        <path d="M38.8 44.4 C39.8 48.2 43.4 50.8 47.4 50.6 C46 48.6 45.8 45.8 46.4 43.2 Z" />
      </g>
      <circle cx="51.4" cy="33.6" r="1.9" fill="var(--bg)" />
    </svg>
  );
}
