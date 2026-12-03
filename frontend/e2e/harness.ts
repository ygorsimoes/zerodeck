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

const bootstrapUrl = new URL('bootstrap.js', scope.__zerodeckFrontendBase as string).href;
await import(/* @vite-ignore */ bootstrapUrl);
