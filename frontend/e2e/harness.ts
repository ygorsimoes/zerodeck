/**
 * Browser harness for the packaged frontend.
 *
 * Steam normally owns the React runtime. A plain browser has none, so this entry bundles React and
 * installs the globals the production bundle externalizes. It then loads the **packaged**
 * `bootstrap.js` from the daemon, exactly as Steam does; bundling the source bootstrap here would
 * let the browser suite pass while the archive's real bootstrap is broken.
 */
import * as React from 'react';
import * as jsxRuntime from 'react/jsx-runtime';
import * as ReactDOM from 'react-dom';
import { createRoot } from 'react-dom/client';

const scope = globalThis as Record<string, unknown>;
scope.SP_REACT = React;
scope.SP_REACTDOM = { ...ReactDOM, createRoot };
scope.SP_JSX = {
  jsx: jsxRuntime.jsx,
  jsxs: jsxRuntime.jsxs,
  Fragment: jsxRuntime.Fragment,
};
scope.__zerodeckFrontendBase = new URL('/frontend/', window.location.href).href;
scope.__zerodeckCef = {};

// `?native=1` installs a fake Webpack QAM renderer so the packaged bundle exercises the native
// tab lifecycle instead of silently falling back to the overlay.
if (new URLSearchParams(window.location.search).get('native') === '1') {
  const modules: Record<string, { exports: unknown }> = {
    'zerodeck-e2e-qam': {
      exports: {
        QuickAccessMenuBrowserView: (props: { tabs?: unknown[] }) => ({
          props: { ...props, tabs: props.tabs ?? [] },
        }),
      },
    },
  };
  const requireStub = { c: modules };
  const chunks: unknown[] = [];
  chunks.push = (...items: unknown[]) => {
    for (const item of items) {
      const tuple = item as [unknown, unknown, (request: unknown) => void];
      tuple[2]?.(requireStub);
    }
    return chunks.length;
  };
  scope.webpackChunksteamui = chunks;

  // Match a Steam QAM column that still fits narrow viewports used by the responsive e2e specs.
  document.documentElement.style.margin = '0';
  document.body.style.margin = '0';
  const root = document.createElement('div');
  root.id = 'native-qam-root';
  root.style.cssText =
    'box-sizing:border-box;width:min(360px,100vw);max-width:100vw;height:720px;background:#1b2838';
  document.body.append(root);
  let mounted = false;
  const tab = () => {
    const exports = modules['zerodeck-e2e-qam']?.exports as Record<string, unknown>;
    const renderer = exports.QuickAccessMenuBrowserView as (value: unknown) => unknown;
    const output = renderer({}) as { props?: { tabs?: Array<Record<string, unknown>> } };
    return output.props?.tabs?.find((entry) => entry.id === 'zerodeck-qam');
  };
  scope.__zerodeckE2eMountNative = () => {
    if (mounted) return true;
    const entry = tab();
    if (!entry) return false;
    createRoot(root).render(entry.content as React.ReactNode);
    mounted = true;
    return true;
  };
  scope.__zerodeckE2eSetNativeVisible = (visible: boolean) => {
    const entry = tab();
    const setter = entry?.qAMVisibilitySetter;
    if (typeof setter === 'function') setter(visible);
  };
}

const bootstrapUrl = new URL('bootstrap.js', scope.__zerodeckFrontendBase as string).href;
await import(/* @vite-ignore */ bootstrapUrl);
