// Numbers, sizes, dates and times by the locale of the language shown.
import { locale } from './i18n';
import { t } from './i18n';

const nf = (opts?: Intl.NumberFormatOptions) => new Intl.NumberFormat(locale.value, opts);

export const fmtNum = (n: number) => nf().format(n);
export const fmtPercent = (fraction: number) => nf({ style: 'percent', maximumFractionDigits: 0 }).format(fraction);

/** 0.3 GB, 410 MB: from megabytes. */
export function fmtMB(mb: number): string {
  if (mb >= 1000) return nf({ style: 'unit', unit: 'gigabyte', unitDisplay: 'short', maximumFractionDigits: 1 }).format(mb / 1000);
  return nf({ style: 'unit', unit: 'megabyte', unitDisplay: 'short', maximumFractionDigits: 0 }).format(mb);
}
export const fmtGB = (gb: number) => nf({ style: 'unit', unit: 'gigabyte', unitDisplay: 'short', maximumFractionDigits: 1 }).format(gb);

export const fmtMs = (ms: number) => nf({ style: 'unit', unit: 'millisecond', unitDisplay: 'short', maximumFractionDigits: 0 }).format(ms);

/** "5 minutes", "2 hours": a span of seconds, in the unit that fits; under a minute it says so. */
export function fmtSpan(seconds: number): string {
  const unit = (n: number, u: string) => nf({ style: 'unit', unit: u, unitDisplay: 'long', maximumFractionDigits: 0 }).format(n);
  if (seconds < 45) return t('under a minute');
  if (seconds < 90 * 60) return unit(Math.max(1, Math.round(seconds / 60)), 'minute');
  if (seconds < 36 * 3600) return unit(Math.round(seconds / 3600), 'hour');
  return unit(Math.round(seconds / 86400), 'day');
}

export const fmtTime = (ms: number) => new Intl.DateTimeFormat(locale.value, { timeStyle: 'short' }).format(ms);
export const fmtDate = (ms: number) => new Intl.DateTimeFormat(locale.value, { dateStyle: 'medium' }).format(ms);

const DAY = 86400000;
const dayStart = (ms: number) => {
  const d = new Date(ms);
  d.setHours(0, 0, 0, 0);
  return d.getTime();
};

/** "yesterday, 03:12", "tomorrow, 03:00", else "28 Nov 2026, 03:12". */
export function fmtWhen(ms: number, now = Date.now()): string {
  const days = Math.round((dayStart(ms) - dayStart(now)) / DAY);
  if (Math.abs(days) <= 1) {
    const word = new Intl.RelativeTimeFormat(locale.value, { numeric: 'auto' }).format(days, 'day');
    return t('{day}, {time}', { day: upperFirst(word), time: fmtTime(ms) });
  }
  return new Intl.DateTimeFormat(locale.value, { dateStyle: 'medium', timeStyle: 'short' }).format(ms);
}

/** The time of day, with the day only when it is not today: "14:30", "tomorrow, 06:00". */
export function fmtUntil(ms: number, now = Date.now()): string {
  return dayStart(ms) === dayStart(now) ? fmtTime(ms) : fmtWhen(ms, now);
}

/** "2026-11" as "November 2026". */
export function fmtMonth(month: string): string {
  const [y, m] = month.split('-').map(Number);
  if (!y || !m) return month;
  return new Intl.DateTimeFormat(locale.value, { month: 'long', year: 'numeric' }).format(new Date(y, m - 1, 15));
}

function upperFirst(s: string): string {
  if (!s) return s;
  const first = s[0];
  return /[぀-ヿ一-鿿]/.test(first) ? s : first.toLocaleUpperCase(locale.value) + s.slice(1);
}
