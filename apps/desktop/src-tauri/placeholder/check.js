// A stand-in for the pages (apps/desktop/ui): calls the commands and listens to the events, to show that the shell works.
(function () {
  var internals = window.__TAURI_INTERNALS__;
  var q = new URLSearchParams(location.search);
  document.getElementById('which').textContent = '(' + (q.get('window') || '?') + (q.get('page') ? ', ' + q.get('page') : '') + ')';
  var out = [];
  function line(ok, text) { out.push((ok ? '✓ ' : '✗ ') + text); document.getElementById('checks').textContent = out.join('\n'); }
  function call(cmd, args) { return internals.invoke(cmd, args || {}); }
  var events = 0;
  internals.invoke('plugin:event|listen', { event: 'state', target: { kind: 'Any' }, handler: internals.transformCallback(function (e) {
    events++; show(e.payload); document.title = 'Grayling (' + events + ' state events)';
  }) }).then(function () { line(true, 'listening to the state event'); }, function (e) { line(false, 'listen: ' + e); });
  function show(s) {
    var t = JSON.parse(JSON.stringify(s));
    if (t.host && t.host.status) t.host.status = { state: t.host.status.state, detail: t.host.status.detail, engine: t.host.status.engine };
    if (t.host && t.host.settings) t.host.settings = '…';
    document.getElementById('state').textContent = JSON.stringify(t, null, 2);
  }
  call('app_state').then(function (s) { line(true, 'app_state: version ' + s.version + ', ' + s.platform + ', host ' + (s.host.connected ? 'connected' : 'not connected')); show(s); }, function (e) { line(false, 'app_state: ' + e); });
  call('open_url', { url: 'https://evil.example/' }).then(function () { line(false, 'open_url let a bad address through'); }, function () { line(true, 'open_url refuses an address that is not on the list'); });
  setTimeout(function () {
    call('try_suggest', { request: { surface: 'text', text: 'Please let me know if you have any ques', client: 'check' } }).then(function (r) {
      line(true, 'try_suggest: ' + (r ? JSON.stringify({ word: r.word, show: r.show }) : 'null'));
    }, function (e) { line(false, 'try_suggest: ' + e); });
  }, 1500);
  setTimeout(function () { call('bag_list', { limit: 5 }).then(function (r) { line(true, 'bag_list: ' + r.total + ' sentences'); }, function (e) { line(false, 'bag_list: ' + e); }); }, 800);
  try { eval('1'); line(false, 'the CSP lets eval run'); } catch (e) { line(true, 'the CSP stops eval'); }
})();
