/**
 * Browser harness for the packaged frontend.
 *
 * Steam normally owns the React runtime. A plain browser has none, so this entry bundles React and
 * installs the globals the production bundle externalizes before importing the real bootstrap. The
 * bootstrap then loads `index.js` from the daemon, exactly as it does inside Steam.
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

await import('../src/bootstrap.ts');
