import type { Browser, BrowserContext, Page } from 'playwright-core';

export const UI: string;
export const DIST: string;
export const SIZES: { welcome: { width: number; height: number }; settings: { width: number; height: number }; narrow: { width: number; height: number } };
export function serve(root?: string): Promise<{ port: number; missing: string[]; close: () => Promise<void> }>;
export function findChromium(): string | null;
export function launch(): Promise<Browser>;
export interface PageOptions {
  scenario?: string;
  window?: 'welcome' | 'settings';
  page?: string;
  theme?: 'dark' | 'light';
  lang?: string;
  scale?: number;
  platform?: string;
  status?: string;
  by?: string;
  live?: number | string;
  size?: { width: number; height: number };
  motion?: boolean;
  /** Freeze Object.prototype before the page starts (as the app's web view does). */
  freeze?: boolean;
  dpr?: number;
}
export function pageUrl(port: number, o: PageOptions): string;
export function openPage(browser: Browser, port: number, o: PageOptions): Promise<{ page: Page; context: BrowserContext; problems: string[] }>;
