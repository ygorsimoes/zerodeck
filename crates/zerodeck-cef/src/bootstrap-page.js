// Injected into the Steam page (not part of the loader bundle) before `bootstrap.js` runs.
//
// It records which injection attempt owns the page and only reuses a mount that reported itself
// active. A pending or failed attempt is replaced, so a loader script that never executed or threw
// cannot pin the page to a dead bootstrap. `bootstrap.js` moves the state to `loading` and then
// `failed` or `active`; `index.js` marks it `active` once the panel React tree commits.
function zerodeckBootstrap(page) {
  const info = page.__zerodeckCef || {};
  const state = page.__zerodeckBootstrap;

  if (state && state.status === 'active') {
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
