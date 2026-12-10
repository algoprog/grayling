// The parts every page is made of: real buttons, switches, radio groups, a progress bar, a confirm dialog. Each is labelled for a
// screen reader (by the row it sits in, or by its own `label`) and works with the keyboard alone.
import { createContext, type ComponentChildren, type JSX } from 'preact';
import { useContext, useEffect, useId, useRef, useState } from 'preact/hooks';
import { signal } from '@preact/signals';
import { t } from '../i18n';
import { lastError } from '../ipc';
import { Icon, type IconName } from './icons';

// ---- a row: a label, a line under it, and the control at the end

const RowIds = createContext<{ label: string; hint: string; control: string } | null>(null);

export function Row({ label, hint, children, icon, stack, lead }: { label: ComponentChildren; hint?: ComponentChildren; children?: ComponentChildren; icon?: IconName; stack?: boolean; lead?: ComponentChildren }) {
  const id = useId();
  const ids = { label: id + '-l', hint: id + '-h', control: id + '-c' };
  return (
    <RowIds.Provider value={hint ? ids : { ...ids, hint: '' }}>
      <div class={'row' + (stack ? ' row-stack' : '')}>
        {icon && <Icon name={icon} class="row-icon" />}
        {lead}
        <div class="row-text">
          <label class="row-label" id={ids.label} for={ids.control}>
            {label}
          </label>
          {hint && (
            <div class="row-hint" id={ids.hint}>
              {hint}
            </div>
          )}
        </div>
        {children && <div class="row-control">{children}</div>}
      </div>
    </RowIds.Provider>
  );
}

const useIds = () => useContext(RowIds);

export function Group({ title, children, note }: { title?: ComponentChildren; children: ComponentChildren; note?: ComponentChildren }) {
  const id = useId();
  return (
    <section class="group" aria-labelledby={title ? id : undefined}>
      {title && (
        <h2 class="group-title" id={id}>
          {title}
        </h2>
      )}
      <div class="card">{children}</div>
      {note && <p class="group-note">{note}</p>}
    </section>
  );
}

// ---- switch

export function Switch({ on, onChange, label, disabled, target }: { on: boolean; onChange: (on: boolean) => void; label?: string; disabled?: boolean; target?: string }) {
  const ids = useIds();
  return (
    <button
      type="button"
      role="switch"
      class="switch"
      id={ids?.control}
      data-target={target}
      aria-checked={on}
      aria-label={label}
      aria-labelledby={label ? undefined : ids?.label}
      aria-describedby={ids?.hint || undefined}
      disabled={disabled}
      onClick={() => onChange(!on)}
    >
      <span class="switch-knob" aria-hidden="true" />
    </button>
  );
}

// ---- a box to tick

export function Check({ checked, onChange, children, disabled }: { checked: boolean; onChange: (v: boolean) => void; children: ComponentChildren; disabled?: boolean }) {
  return (
    <label class={'check' + (disabled ? ' check-disabled' : '')}>
      <input type="checkbox" checked={checked} disabled={disabled} onChange={(e) => onChange(e.currentTarget.checked)} />
      <span class="check-box" aria-hidden="true">
        <Icon name="check" size={14} />
      </span>
      <span class="check-text">{children}</span>
    </label>
  );
}

// ---- a choice of a few: a radio group with the arrow keys

export interface Option<T extends string | number> {
  value: T;
  label: ComponentChildren;
}

export function Segmented<T extends string | number>({ value, options, onChange, label, disabled }: { value: T; options: Option<T>[]; onChange: (v: T) => void; label?: string; disabled?: boolean }) {
  const ids = useIds();
  const ref = useRef<HTMLDivElement>(null);
  // The choice shows at once; the state comes back a moment later (a quick second key press must start from the first).
  const [local, setLocal] = useState(value);
  useEffect(() => setLocal(value), [value]);
  const idx = Math.max(0, options.findIndex((o) => o.value === local));
  const choose = (v: T) => (setLocal(v), onChange(v));
  const move = (to: number) => {
    const n = (to + options.length) % options.length;
    choose(options[n].value);
    queueMicrotask(() => ref.current?.querySelectorAll<HTMLButtonElement>('[role=radio]')[n]?.focus());
  };
  const key = (e: KeyboardEvent) => {
    const rtl = getComputedStyle(e.currentTarget as Element).direction === 'rtl';
    if (e.key === 'ArrowRight') move(idx + (rtl ? -1 : 1));
    else if (e.key === 'ArrowLeft') move(idx + (rtl ? 1 : -1));
    else if (e.key === 'ArrowDown') move(idx + 1);
    else if (e.key === 'ArrowUp') move(idx - 1);
    else return;
    e.preventDefault();
  };
  return (
    <div class="seg" role="radiogroup" ref={ref} aria-label={label} aria-labelledby={label ? undefined : ids?.label} aria-describedby={ids?.hint || undefined} onKeyDown={key}>
      {options.map((o, i) => (
        <button type="button" role="radio" class="seg-opt" key={String(o.value)} aria-checked={i === idx} tabIndex={i === idx ? 0 : -1} disabled={disabled} onClick={() => choose(o.value)}>
          {o.label}
        </button>
      ))}
    </div>
  );
}

// ---- select (the system's own, drawn to match)

export function Select<T extends string | number>({ value, options, onChange, label }: { value: T; options: Option<T>[]; onChange: (v: T) => void; label?: string }) {
  const ids = useIds();
  return (
    <span class="select">
      <select
        id={ids?.control}
        value={String(value)}
        aria-label={label}
        aria-labelledby={label ? undefined : ids?.label}
        aria-describedby={ids?.hint || undefined}
        onChange={(e) => {
          const raw = e.currentTarget.value;
          const o = options.find((x) => String(x.value) === raw);
          if (o) onChange(o.value);
        }}
      >
        {options.map((o) => (
          <option key={String(o.value)} value={String(o.value)}>
            {o.label}
          </option>
        ))}
      </select>
      <Icon name="down" size={16} class="select-chevron" />
    </span>
  );
}

// ---- a slider with its value

export function Slider({ value, min, max, step, onChange, format, label }: { value: number; min: number; max: number; step: number; onChange: (v: number) => void; format: (v: number) => string; label?: string }) {
  const ids = useIds();
  // The thumb follows the hand at once; the value is sent at most every 100 ms, and the state that comes back does not move the thumb
  // while a value is waiting to be sent.
  const [local, setLocal] = useState(value);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const latest = useRef(value);
  useEffect(() => {
    if (!timer.current) setLocal(value);
  }, [value]);
  useEffect(() => () => void (timer.current && clearTimeout(timer.current)), []);
  const move = (v: number) => {
    setLocal(v);
    latest.current = v;
    if (!timer.current)
      timer.current = setTimeout(() => {
        timer.current = null;
        onChange(latest.current);
      }, 100);
  };
  const pct = ((local - min) / (max - min)) * 100;
  return (
    <span class="range">
      <input
        type="range"
        min={min}
        max={max}
        step={step}
        value={local}
        id={ids?.control}
        aria-label={label}
        aria-labelledby={label ? undefined : ids?.label}
        aria-valuetext={format(local)}
        style={{ '--fill': pct + '%' }}
        onInput={(e) => move(Number(e.currentTarget.value))}
      />
      <output class="range-value" aria-hidden="true">
        {format(local)}
      </output>
    </span>
  );
}

// ---- a line of text, sent when the person is done with it (Enter, or leaving the field)

/** `check` gives what is wrong with the text, or null: a wrong one is not sent, and the field says why. Esc puts back what was there. */
export function TextField({ value, onCommit, check, placeholder, label }: { value: string; onCommit: (v: string) => void; check?: (v: string) => string | null; placeholder?: string; label?: string }) {
  const ids = useIds();
  const errorId = useId();
  const [local, setLocal] = useState(value);
  const [error, setError] = useState<string | null>(null);
  useEffect(() => setLocal(value), [value]);
  const commit = () => {
    const v = local.trim();
    const wrong = check?.(v) ?? null;
    setError(wrong);
    if (wrong) return;
    setLocal(v);
    if (v !== value) onCommit(v);
  };
  return (
    <span class="text-field">
      <input
        type="url"
        spellcheck={false}
        autocomplete="off"
        id={ids?.control}
        value={local}
        placeholder={placeholder}
        aria-label={label}
        aria-labelledby={label ? undefined : ids?.label}
        aria-describedby={[ids?.hint, error && errorId].filter(Boolean).join(' ') || undefined}
        aria-invalid={error ? true : undefined}
        onInput={(e) => (setLocal(e.currentTarget.value), setError(null))}
        onBlur={commit}
        onKeyDown={(e) => {
          if (e.key === 'Enter') commit();
          else if (e.key === 'Escape') (setLocal(value), setError(null));
        }}
      />
      {error && (
        <span class="text-field-error" id={errorId} role="alert">
          {error}
        </span>
      )}
    </span>
  );
}

// ---- buttons

type BtnProps = {
  children: ComponentChildren;
  onClick?: () => void;
  kind?: 'default' | 'primary' | 'danger' | 'quiet';
  small?: boolean;
  disabled?: boolean;
  icon?: IconName;
  label?: string;
  busy?: boolean;
  type?: 'button' | 'submit';
  class?: string;
};
export function Button({ children, onClick, kind = 'default', small, disabled, icon, label, busy, type = 'button', class: cls }: BtnProps) {
  return (
    <button type={type} class={`btn btn-${kind}${small ? ' btn-small' : ''}${cls ? ' ' + cls : ''}`} onClick={onClick} disabled={disabled || busy} aria-label={label} aria-busy={busy || undefined}>
      {icon && <Icon name={icon} size={small ? 16 : 18} />}
      {children !== '' && children !== undefined && <span>{children}</span>}
    </button>
  );
}

export function IconButton({ icon, label, onClick, danger }: { icon: IconName; label: string; onClick: () => void; danger?: boolean }) {
  return (
    <button type="button" class={'icon-btn' + (danger ? ' icon-btn-danger' : '')} aria-label={label} title={label} onClick={onClick}>
      <Icon name={icon} size={18} />
    </button>
  );
}

/** A link that opens in the system's browser (the pages open no address themselves). */
export function Link({ children, onClick, label }: { children: ComponentChildren; onClick: () => void; label?: string }) {
  return (
    <button type="button" class="link" onClick={onClick} aria-label={label}>
      {children}
    </button>
  );
}

// ---- progress

export function Progress({ value, label, small }: { value: number | null; label: string; small?: boolean }) {
  const pct = value === null ? null : Math.round(Math.min(1, Math.max(0, value)) * 100);
  return (
    <div class={'progress' + (pct === null ? ' progress-wait' : '') + (small ? ' progress-small' : '')} role="progressbar" aria-label={label} aria-valuemin={0} aria-valuemax={100} aria-valuenow={pct ?? undefined}>
      <div class="progress-fill" style={pct === null ? undefined : { width: pct + '%' }} />
    </div>
  );
}

/** Tells a screen reader of progress in steps of ten per cent (the bar itself changes every moment and is not read out). */
export function Announce({ text }: { text: string }) {
  return (
    <div class="sr-only" role="status" aria-live="polite">
      {text}
    </div>
  );
}

// ---- a dot and a key

export function Dot({ tone }: { tone: 'on' | 'busy' | 'quiet' | 'warn' | 'bad' }) {
  return <span class={`dot dot-${tone}`} aria-hidden="true" />;
}

export function Kbd({ children }: { children: ComponentChildren }) {
  return <kbd class="kbd">{children}</kbd>;
}

// ---- a notice

export function Banner({ tone, title, children, actions }: { tone: 'info' | 'warn' | 'bad' | 'good'; title: ComponentChildren; children?: ComponentChildren; actions?: ComponentChildren }) {
  const icon: IconName = tone === 'bad' ? 'error' : tone === 'warn' ? 'warn' : tone === 'good' ? 'check' : 'info';
  return (
    <div class={`banner banner-${tone}`} role={tone === 'bad' ? 'alert' : 'group'}>
      <Icon name={icon} class="banner-icon" />
      <div class="banner-body">
        <div class="banner-title">{title}</div>
        {children && <div class="banner-text">{children}</div>}
        {actions && <div class="banner-actions">{actions}</div>}
      </div>
    </div>
  );
}

// ---- a part that opens

export function Disclosure({ summary, children }: { summary: ComponentChildren; children: ComponentChildren }) {
  return (
    <details class="disclosure">
      <summary>
        <Icon name="chevron" size={16} class="disclosure-chevron" />
        <span>{summary}</span>
      </summary>
      <div class="disclosure-body">{children}</div>
    </details>
  );
}

// ---- a question before something that cannot be taken back

interface Ask {
  title: string;
  text: string;
  yes: string;
  danger?: boolean;
  done: (yes: boolean) => void;
}
const asking = signal<Ask | null>(null);

/** Ask before deleting: resolves true on the button that does it. */
export function confirmAction(a: { title: string; text: string; yes: string; danger?: boolean }): Promise<boolean> {
  return new Promise((resolve) => {
    asking.value = { ...a, done: resolve };
  });
}

export function Confirmer() {
  const a = asking.value;
  const ref = useRef<HTMLDialogElement>(null);
  const id = useId();
  useEffect(() => {
    const d = ref.current;
    if (a && d && !d.open) d.showModal();
  }, [a]);
  if (!a) return null;
  const close = (yes: boolean) => {
    ref.current?.close();
    asking.value = null;
    a.done(yes);
  };
  return (
    <dialog ref={ref} class="dialog" aria-labelledby={id + '-t'} aria-describedby={id + '-d'} onCancel={(e) => (e.preventDefault(), close(false))}>
      <h2 id={id + '-t'}>{a.title}</h2>
      <p id={id + '-d'}>{a.text}</p>
      <div class="dialog-actions">
        <Button onClick={() => close(false)}>{t('Cancel')}</Button>
        <Button kind={a.danger ? 'danger' : 'primary'} onClick={() => close(true)}>
          {a.yes}
        </Button>
      </div>
    </dialog>
  );
}

// ---- what went wrong, once

export function Toasts() {
  const e = lastError.value;
  useEffect(() => {
    if (!e) return;
    const id = setTimeout(() => {
      if (lastError.value === e) lastError.value = null;
    }, 8000);
    return () => clearTimeout(id);
  }, [e]);
  return (
    <div class="toasts" aria-live="assertive">
      {e && (
        <div class="toast" role="alert">
          <Icon name="error" class="toast-icon" />
          <span>{t('That did not work: {error}', { error: e.text })}</span>
          <IconButton icon="close" label={t('Close')} onClick={() => (lastError.value = null)} />
        </div>
      )}
    </div>
  );
}

/** A heading for the page, focused when the page changes so that a screen reader says where it is. */
export function PageTitle({ children }: { children: ComponentChildren }): JSX.Element {
  return (
    <h1 class="page-title" tabIndex={-1}>
      {children}
    </h1>
  );
}
