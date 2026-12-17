// Injected into the Steam page (not part of the loader bundle) before `bootstrap.js` runs.
//
// It records which injection attempt owns the page and only reuses a mount that reported itself
// active. A pending or failed attempt is replaced, so a loader script that never executed or threw
// cannot pin the page to a dead bootstrap. `bootstrap.js` moves the state to `loading` and then
// `failed` or `active`; `index.js` marks it `active` once the panel React tree commits.
function zerodeckBootstrap(page) {
  const info = page.__zerodeckCef || {};
  const state = page.__zerodeckBootstrap;
  const sameContext = (state?.context ?? '') === (info.context ?? '');

  // Reuse an active mount only when the injection targets the same CEF context. A newer attempt
  // for that context is adopted by the live mount without tearing it down; another context must
  // replace the mount instead of pointing its attempt at an unrelated document.
  if (state && state.status === 'active' && sameContext) {
    state.instance = info.instance ?? state.instance;
    state.context = info.context ?? state.context;
    state.attempt = info.attempt ?? state.attempt;
    page.dispatchEvent(new page.CustomEvent('zerodeck:cef-attempt', { detail: info }));
    return;
  }

  page.__zerodeckBootstrap = {
    status: 'pending',
    instance: info.instance,
    context: info.context,
    attempt: info.attempt,
  };
  // Lets the current loader instance release its socket, listeners, timers and React root before
  // the replacement module runs.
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
