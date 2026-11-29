// A page for the tests that need one: jsdom, put in the globals the way a browser has them.
import { JSDOM } from 'jsdom';

const NAMES = ['window', 'document', 'HTMLElement', 'HTMLInputElement', 'HTMLTextAreaElement', 'HTMLButtonElement', 'Node', 'Element', 'Event', 'KeyboardEvent', 'MouseEvent', 'MutationObserver', 'getComputedStyle', 'requestAnimationFrame', 'cancelAnimationFrame'] as const;

export interface Page {
  dom: JSDOM;
  /** Pretend the screen has no hover (a phone): `(hover:none)` matches. */
  touch: boolean;
  window: JSDOM['window'];
  document: Document;
  /** Take the globals away again. */
  close(): void;
}

/** A fresh page in the globals. jsdom has no ResizeObserver, matchMedia or layout: the first two are stubbed, the third is all zeros. */
export function openPage(html = '<!doctype html><body><div id="root" style="position:relative"></div></body>'): Page {
  const dom = new JSDOM(html, { pretendToBeVisual: true, url: 'http://localhost/' });
  const w = dom.window as unknown as Record<string, unknown>;
  const g = globalThis as Record<string, unknown>;
  const saved: Record<string, PropertyDescriptor | undefined> = {};
  const set = (k: string, v: unknown) => {
    saved[k] ??= Object.getOwnPropertyDescriptor(globalThis, k);
    Object.defineProperty(globalThis, k, { value: v, configurable: true, writable: true });
  };
  for (const k of NAMES) set(k, typeof w[k] === 'function' && !/^[A-Z]/.test(k) ? (w[k] as (...a: unknown[]) => unknown).bind(dom.window) : w[k]);
  set('ResizeObserver', class {
    observe() {}
    unobserve() {}
    disconnect() {}
  });
  const page: Page = {
    dom,
    touch: false,
    window: dom.window,
    document: dom.window.document,
    close() {
      for (const [k, d] of Object.entries(saved)) {
        if (d) Object.defineProperty(globalThis, k, d);
        else delete g[k];
      }
      delete g.IS_REACT_ACT_ENVIRONMENT;
      dom.window.close();
    },
  };
  set('matchMedia', (q: string) => ({ matches: page.touch && q.includes('hover:none'), media: q, addEventListener() {}, removeEventListener() {} }));
  g.IS_REACT_ACT_ENVIRONMENT = true;
  return page;
}

export const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

/** Type text into a box at its caret the way a person does (one input event). */
export function typeInto(el: HTMLTextAreaElement | HTMLInputElement, s: string) {
  const at = el.selectionEnd ?? el.value.length;
  const proto = el.tagName === 'INPUT' ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
  Object.getOwnPropertyDescriptor(proto, 'value')!.set!.call(el, el.value.slice(0, at) + s + el.value.slice(at));
  el.setSelectionRange(at + s.length, at + s.length);
  el.dispatchEvent(new Event('input', { bubbles: true }));
}

/** A key press on a box; true when something called preventDefault on it. */
export function press(el: Element, key: string, init: KeyboardEventInit = {}): boolean {
  const e = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true, ...init });
  el.dispatchEvent(e);
  return e.defaultPrevented;
}
