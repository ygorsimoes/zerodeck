(() => {
  const scope = window;
  const document = scope.document;
  const globals = {};
  for (const name of [
    'webpackChunksteamui',
    'SP_REACT',
    'SP_REACTDOM',
    'SP_JSX',
    'SteamClient',
    'SteamUIStore',
    'DeckyPluginLoader',
    'DeckyBackend',
    'g_PopupManager',
    '__zerodeckOwner',
  ]) {
    globals[name] = typeof scope[name] !== 'undefined';
  }

  const scripts = Array.from(document.scripts)
    .slice(0, 200)
    .map((script) => ({
      src: script.src || undefined,
      type: script.type || undefined,
      evaluated: 'unknown',
    }));

  const roots = [];
  const nodes = Array.from(document.querySelectorAll('*')).slice(0, 2000);
  for (const node of nodes) {
    for (const key of Object.keys(node)) {
      if (key.indexOf('__reactContainer$') === 0) {
        roots.push({ container: node.id || node.tagName });
      }
    }
  }

  const qamRoot = document.querySelector('#QuickAccess-Menu');
  const ids = [];
  const classes = [];
  const tabKeys = [];
  if (qamRoot) {
    for (const node of Array.from(qamRoot.querySelectorAll('[id]')).slice(0, 200)) {
      if (node.id) ids.push(node.id);
    }
    const seen = new Set();
    for (const node of Array.from(qamRoot.querySelectorAll('[class]')).slice(0, 200)) {
      for (const name of node.classList || []) {
        if (!seen.has(name)) {
          seen.add(name);
          classes.push(name);
        }
      }
    }
    for (const node of Array.from(qamRoot.querySelectorAll('[role="tab"]')).slice(0, 200)) {
      const key = node.id || node.getAttribute('data-tab') || node.getAttribute('aria-label');
      if (key) tabKeys.push(key);
    }
  }

  return {
    title: document.title,
    steam: {
      react:
        scope.SP_REACT && typeof scope.SP_REACT.version === 'string'
          ? scope.SP_REACT.version
          : undefined,
    },
    globals,
    scripts,
    qam: {
      document: `${scope.location.origin}${scope.location.pathname}`,
      title: document.title,
      classes,
      ids,
      tabs: { keys: tabKeys },
      width: scope.innerWidth,
      height: scope.innerHeight,
    },
    react: { roots, fibers: [] },
    modules: {
      registry: Array.isArray(scope.webpackChunksteamui) ? 'webpack' : 'unknown',
      count: undefined,
      candidates: [],
    },
  };
})();
