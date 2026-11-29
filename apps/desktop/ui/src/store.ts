// What the windows share: which page, and the page of programs.
import { signal } from '@preact/signals';
import { ipc } from './ipc';
import type { DesktopSettings, PageId } from './types';
import { PAGES } from './types';

export const page = signal<PageId>('general');
export const pageFocus = signal(0);

export function showPage(p: string) {
  if ((PAGES as string[]).includes(p)) {
    page.value = p as PageId;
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
