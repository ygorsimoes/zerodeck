// Injected into the Steam page (not part of the loader bundle) before `bootstrap.js` runs.
//
// It records which injection attempt owns the page and only reuses a mount that reported itself
// active. A pending or failed attempt is replaced, so a loader script that never executed or threw
// cannot pin the page to a dead bootstrap. `bootstrap.js` moves the state to `loading` and then
// `failed` or `active`; `index.js` marks it `active` once the panel React tree commits.
function zerodeckBootstrap(page) {
  const info = page.__zerodeckCef || {};
  const state = page.__zerodeckBootstrap;
  const mode = typeof page.__zerodeckQamMode === 'string' ? page.__zerodeckQamMode : '';
  const sameContext = (state?.context ?? '') === (info.context ?? '');
  const sameInstance = (state?.instance ?? '') === (info.instance ?? '');
  const sameMode = (state?.mode ?? '') === mode;

  // Reuse an active mount only when the injection targets the same CEF context, daemon instance
  // and effective mode. Any other change replaces the mount so a restarted daemon or a live
  // `qam off|auto|on` transition cannot leave the old surface active.
  if (state && state.status === 'active' && sameContext && sameInstance && sameMode) {
    state.instance = info.instance ?? state.instance;
    state.context = info.context ?? state.context;
    state.attempt = info.attempt ?? state.attempt;
    state.mode = mode || state.mode;
    page.dispatchEvent(new page.CustomEvent('zerodeck:cef-attempt', { detail: info }));
    return;
  }

  page.__zerodeckBootstrap = {
    status: 'pending',
    instance: info.instance,
    context: info.context,
    attempt: info.attempt,
    mode,
  };
  // Lets the current loader instance release its socket, listeners, timers, React root and native
  // patch before the replacement module runs; teardown completes synchronously inside this event.
  page.dispatchEvent(new page.CustomEvent('zerodeck:bootstrap-retry', { detail: info }));

  const stale = page.document.querySelectorAll('script[data-zerodeck-bootstrap]');
  for (let index = 0; index < stale.length; index += 1) {
    if (stale[index].parentNode) {
      stale[index].parentNode.removeChild(stale[index]);
    }
  }

  const query =
    `cef_instance=${encodeURIComponent(info.instance || '')}` +
    `&cef_context=${encodeURIComponent(info.context || '')}` +
    `&cef_attempt=${encodeURIComponent(info.attempt || '')}`;
  const script = page.document.createElement('script');
  script.type = 'module';
  script.dataset.zerodeckBootstrap = info.attempt || '';
  script.src = `${page.__zerodeckFrontendBase}bootstrap.js?${query}`;
  page.document.documentElement.appendChild(script);
}

if (typeof globalThis !== 'undefined') {
  globalThis.zerodeckBootstrap = zerodeckBootstrap;
}
