// UsageBatch: the counts and judged guesses of all text boxes, sent in pieces, with retry; and `grayling/web` loading without a DOM.
import assert from 'node:assert/strict';
import { afterEach, describe, it, mock } from 'node:test';
import { SUGGEST_USAGE_CAP } from '../src/index.js';
import { FLUSH_MS, UsageBatch, type UsagePiece } from '../src/web/usage.js';
import { openPage } from './dom.js';

afterEach(() => mock.timers.reset());

describe('UsageBatch', () => {
  it('sends nothing until it is time, then one piece with the counts added up', async () => {
    mock.timers.enable({ apis: ['setTimeout'] });
    const sent: UsagePiece[] = [];
    const b = new UsageBatch({ send: (p) => (sent.push(p), false) });
    b.record({ shown: 1, typedChars: 3 });
    b.record({ shown: 1, taken: 1, saved: 4 });
    mock.timers.tick(FLUSH_MS - 1);
    assert.equal(sent.length, 0);
    mock.timers.tick(1);
    await Promise.resolve();
    await Promise.resolve();
    assert.equal(sent.length, 1);
    assert.deepEqual({ shown: sent[0].shown, taken: sent[0].taken, saved: sent[0].saved, typedChars: sent[0].typedChars }, { shown: 2, taken: 1, saved: 4, typedChars: 3 });
    assert.equal(sent[0].judged, undefined);
    b.dispose();
  });

  it('a count of zero does not start the clock; nothing to send sends nothing', async () => {
    mock.timers.enable({ apis: ['setTimeout'] });
    const sent: UsagePiece[] = [];
    const b = new UsageBatch({ send: (p) => (sent.push(p), false) });
    b.record({});
    mock.timers.tick(FLUSH_MS * 2);
    await b.flush();
    assert.equal(sent.length, 0);
  });

  it('the judged guesses go with the first piece, never any word', async () => {
    const sent: UsagePiece[] = [];
    const b = new UsageBatch({ send: (p) => (sent.push(p), false) });
    b.record({ shown: 2 });
    b.recordJudged('mix', 0.3, true);
    b.recordJudged('mix', 0.3, false);
    await b.flush();
    assert.equal(sent.length, 1);
    assert.equal(sent[0].judged?.mix?.total[12], 2);
    assert.equal(sent[0].judged?.mix?.right[12], 1);
    // Judged guesses alone are a piece of their own.
    b.recordJudged('slm', 0.9, true);
    await b.flush();
    assert.equal(sent.length, 2);
    assert.equal(sent[1].shown, undefined);
    assert.equal(sent[1].judged?.slm?.right[36], 1);
    b.dispose();
  });

  it('cuts a count above the cap into pieces', async () => {
    const sent: UsagePiece[] = [];
    const b = new UsageBatch({ send: (p) => (sent.push(p), false) });
    b.record({ typedChars: SUGGEST_USAGE_CAP + 1200 });
    await b.flush();
    assert.deepEqual(sent.map((p) => p.typedChars), [SUGGEST_USAGE_CAP, 1200]);
    b.dispose();
  });

  it('a piece that did not get there (true, a throw, a rejection) goes back for the next time; a refused one (false) is dropped', async () => {
    mock.timers.enable({ apis: ['setTimeout'] });
    const answers: (boolean | 'throw' | 'reject')[] = [true, 'throw', 'reject', false];
    const sent: UsagePiece[] = [];
    const b = new UsageBatch({
      send: (p) => {
        sent.push(p);
        const a = answers.shift();
        if (a === 'throw') throw new Error('offline');
        if (a === 'reject') return Promise.reject(new Error('offline'));
        return a ?? false;
      },
    });
    b.record({ shown: 1 });
    b.recordJudged('mix', 0.5, true);
    for (let i = 0; i < 4; i++) {
      await b.flush();
      assert.equal(sent.length, i + 1);
      assert.equal(sent[i].shown, 1, `try ${i + 1} carries the count`);
      assert.equal(sent[i].judged?.mix?.total[20], 1, `try ${i + 1} carries the judged guess`);
    }
    await b.flush();
    assert.equal(sent.length, 4, 'dropped after the refusal: nothing more to send');
    b.dispose();
  });

  it('a retry is scheduled again after the flush time', async () => {
    mock.timers.enable({ apis: ['setTimeout'] });
    const sent: UsagePiece[] = [];
    let first = true;
    const b = new UsageBatch({ send: (p) => (sent.push(p), first ? ((first = false), true) : false) });
    b.record({ shown: 1 });
    b.recordJudged('mix', 0.1, false);
    await b.flush();
    assert.equal(sent.length, 1);
    mock.timers.tick(FLUSH_MS);
    for (let i = 0; i < 5; i++) await Promise.resolve();
    assert.equal(sent.length, 2);
    b.dispose();
  });

  it('discard forgets what was not sent; flushMs sets the wait', async () => {
    mock.timers.enable({ apis: ['setTimeout'] });
    const sent: UsagePiece[] = [];
    const b = new UsageBatch({ send: (p) => (sent.push(p), false), flushMs: 1000 });
    b.record({ shown: 1 });
    b.discard();
    mock.timers.tick(5000);
    await b.flush();
    assert.equal(sent.length, 0);
    b.record({ shown: 1 });
    mock.timers.tick(1000);
    for (let i = 0; i < 4; i++) await Promise.resolve();
    assert.equal(sent.length, 1);
  });

  it('flush says whether the page is leaving', async () => {
    const seen: boolean[] = [];
    const b = new UsageBatch({ send: (_p, leaving) => (seen.push(leaving), false) });
    b.record({ shown: 1 });
    await b.flush();
    b.record({ shown: 1 });
    await b.flush(true);
    assert.deepEqual(seen, [false, true]);
  });

  it('sends when the page is hidden or left, and stops listening on dispose', async () => {
    const page = openPage();
    try {
      const seen: boolean[] = [];
      const b = new UsageBatch({ send: (_p, leaving) => (seen.push(leaving), false) });
      b.record({ shown: 1 });
      Object.defineProperty(page.document, 'visibilityState', { value: 'visible', configurable: true });
      page.document.dispatchEvent(new page.window.Event('visibilitychange'));
      await Promise.resolve();
      assert.deepEqual(seen, [], 'visible: nothing');
      Object.defineProperty(page.document, 'visibilityState', { value: 'hidden', configurable: true });
      page.document.dispatchEvent(new page.window.Event('visibilitychange'));
      await new Promise((r) => setTimeout(r, 5));
      assert.deepEqual(seen, [true]);
      b.record({ shown: 1 });
      page.window.dispatchEvent(new page.window.Event('pagehide'));
      await new Promise((r) => setTimeout(r, 5));
      assert.deepEqual(seen, [true, true]);
      b.dispose();
      b.record({ shown: 1 });
      page.window.dispatchEvent(new page.window.Event('pagehide'));
      await new Promise((r) => setTimeout(r, 5));
      assert.equal(seen.length, 2, 'disposed: no longer listening');
      b.dispose();
    } finally {
      page.close();
    }
  });

  it('flushOnHide: false does not listen at all', async () => {
    const page = openPage();
    try {
      const seen: boolean[] = [];
      const b = new UsageBatch({ send: (_p, l) => (seen.push(l), false), flushOnHide: false });
      b.record({ shown: 1 });
      page.window.dispatchEvent(new page.window.Event('pagehide'));
      await new Promise((r) => setTimeout(r, 5));
      assert.equal(seen.length, 0);
      b.discard();
    } finally {
      page.close();
    }
  });

  it('does not keep a Node process alive (its timer is unref-ed)', () => {
    const b = new UsageBatch({ send: () => false });
    b.record({ shown: 1 });
    // The test runner would hang on exit if the 15 s timer were ref-ed: this test passing and the file ending is the check.
    b.discard();
  });
});

describe('grayling/web without a DOM', () => {
  it('loads and runs the rules in a plain Node process', async () => {
    assert.equal(typeof document, 'undefined');
    assert.equal(typeof window, 'undefined');
    const web = await import('../src/web/index.js');
    assert.equal(typeof web.attach, 'function');
    assert.equal(typeof web.Suggester, 'function');
    assert.equal(web.atWordEnd({ before: 'Hello wor', after: '' }), true);
    const b = new web.UsageBatch({ send: () => false });
    b.record({ shown: 1 });
    b.discard();
    b.dispose();
    const root = await import('../src/index.js');
    assert.equal(root.SUGGEST_DEFAULTS.enabled, true);
    assert.match(web.newClientId(), /^t-[0-9a-f]{16}$/);
    // Using attach() with no DOM is an error you can read, not a crash at import time: it needs a box.
    assert.throws(() => web.attach({} as never, {}), /url.*send/);
  });
});
