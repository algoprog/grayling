// What the windows share: which page, and the page of programs.
import { effect, signal } from '@preact/signals';
import { appState, ipc } from './ipc';
import { RateMeter } from './logic';
import type { DesktopSettings, PageId } from './types';
import { PAGES } from './types';

export const page = signal<PageId>('general');
export const pageFocus = signal(0);
/** A control on the page that was asked for (its `data-target`), to be focused instead of the heading. */
export const pageTarget = signal('');

export function showPage(p: string, target = '') {
  if ((PAGES as string[]).includes(p)) {
    page.value = p as PageId;
    pageTarget.value = target;
    pageFocus.value++;
  }
}

/** Change a setting: the answer is the new state. Errors are shown once, where `ipc` puts them. */
export async function setSetting(patch: Partial<DesktopSettings>) {
  try {
    await ipc.setSettings(patch);
  } catch {
    /* told to the person by the toast */
  }
}

/** Run a command and keep quiet about its failure (the toast has said it). */
export async function quietly<T>(p: Promise<T>): Promise<T | undefined> {
  try {
    return await p;
  } catch {
    return undefined;
  }
}

/** The seconds left of the download under way, worked out from its pace (the host tells none): known only after a while. */
export const setupEta = signal<number | undefined>(undefined);
const meter = new RateMeter();
effect(() => {
  const u = appState.value?.host.status?.setup;
  if (!u || appState.value?.host.status?.state !== 'setting-up') {
    meter.reset();
    setupEta.value = undefined;
  } else setupEta.value = meter.sample(u.what, u.done, u.total, Date.now());
});
