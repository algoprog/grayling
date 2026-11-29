// A few of Playwright's waiting assertions for vitest: each looks again until it holds (5 s), then says what it saw.
import type { Locator } from 'playwright-core';
import { expect, vi } from 'vitest';

const norm = (s: string | null | undefined) => (s ?? '').replace(/\s+/g, ' ').trim();
const same = (got: string, want: string | RegExp) => (typeof want === 'string' ? got === want : want.test(got));

async function until(f: () => Promise<void>) {
  await vi.waitFor(f, { timeout: 5000, interval: 40 });
}

export function ex(l: Locator) {
  return {
    text: (want: string | RegExp) => until(async () => void expect(norm(await l.first().textContent({ timeout: 300 })), 'text').toSatisfy((g: string) => same(g, want))),
    notText: (want: string) => until(async () => void expect(norm(await l.first().textContent({ timeout: 300 })), 'text').not.toBe(want)),
    contains: (want: string | RegExp) => until(async () => void expect(norm(await l.first().textContent({ timeout: 300 })), 'text').toSatisfy((g: string) => (typeof want === 'string' ? g.includes(want) : want.test(g)))),
    visible: () => until(async () => void expect(await l.first().isVisible(), 'visible').toBe(true)),
    count: (n: number) => until(async () => void expect(await l.count(), 'count').toBe(n)),
    attr: (name: string, want: string | RegExp) => until(async () => void expect(await l.first().getAttribute(name, { timeout: 300 }), name).toSatisfy((g: string | null) => g !== null && same(g, want))),
    value: (want: string) => until(async () => void expect(await l.first().inputValue({ timeout: 300 }), 'value').toBe(want)),
    focused: () => until(async () => void expect(await l.first().evaluate((e) => e === document.activeElement), 'focused').toBe(true)),
    disabled: () => until(async () => void expect(await l.first().isDisabled(), 'disabled').toBe(true)),
    css: (prop: string, want: string) => until(async () => void expect(await l.first().evaluate((e, p) => getComputedStyle(e).getPropertyValue(p), prop), prop).toBe(want)),
  };
}
