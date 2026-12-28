/**
 * Central React contract for the Steam runtime bridge and the Vite external shims.
 *
 * Every export that ZeroDeck or a Decky plugin may import from a Steam-provided React module is
 * classified here. `required` exports are the ones this build actually executes before and while
 * rendering the panel, `feature` exports belong to a specific optional surface, and `compat`
 * exports exist only to keep plugin bundles working when Steam does not expose them.
 */

/** Global properties through which Steam exposes the React modules to the page. */
export type SteamGlobalKey = 'SP_REACT' | 'SP_REACTDOM' | 'SP_JSX';
/** Execution class: required for boot, optional feature, or plugin compatibility only. */
export type ReactApiClass = 'required' | 'feature' | 'compat';

/** Expected global name and export classification for one Steam-provided module. */
export interface SteamGlobalModuleContract {
  readonly globalKey: SteamGlobalKey;
  readonly exports: Readonly<Record<string, ReactApiClass>>;
}

/** Complete classification of the Steam React global modules and their exports. */
export const STEAM_GLOBAL_CONTRACT: Readonly<Record<string, SteamGlobalModuleContract>> = {
  react: {
    globalKey: 'SP_REACT',
    exports: {
      // Used directly by the ZeroDeck panel and compatibility surface.
      Component: 'required',
      createElement: 'required',
      useCallback: 'required',
      useEffect: 'required',
      useMemo: 'required',
      useRef: 'required',
      useState: 'required',
      // Required for JSX fragments/fallback, but not every entry path renders JSX directly.
      Fragment: 'feature',
      // Optional Decky plugin compatibility.
      Children: 'compat',
      PureComponent: 'compat',
      StrictMode: 'compat',
      Suspense: 'compat',
      createContext: 'compat',
      forwardRef: 'compat',
      lazy: 'compat',
      memo: 'compat',
      useContext: 'compat',
      useLayoutEffect: 'compat',
      useReducer: 'compat',
    },
  },
  'react/jsx-runtime': {
    globalKey: 'SP_JSX',
    exports: {
      jsx: 'required',
      jsxs: 'required',
      Fragment: 'feature',
    },
  },
  'react-dom': {
    globalKey: 'SP_REACTDOM',
    exports: {
      // Mounting the overlay panel and DFL modals requires a root factory.
      createRoot: 'required',
      // Portal helpers are used by individual UI features; their absence does not stop startup.
      createPortal: 'feature',
      // Optional Decky/plugin compatibility. Never required by the bootstrap.
      flushSync: 'compat',
      hydrateRoot: 'compat',
    },
  },
  'react-dom/client': {
    globalKey: 'SP_REACTDOM',
    exports: {
      createRoot: 'required',
      hydrateRoot: 'compat',
      version: 'compat',
    },
  },
};

/** Lists every export name the contract knows for a React module, or `[]` if unknown. */
export function steamGlobalNamedExports(pkg: string): string[] {
  const contract = STEAM_GLOBAL_CONTRACT[pkg];
  return contract ? Object.keys(contract.exports) : [];
}

/** Returns the execution class of one export, or `undefined` when it is not contracted. */
export function classifySteamGlobalExport(pkg: string, name: string): ReactApiClass | undefined {
  return STEAM_GLOBAL_CONTRACT[pkg]?.exports[name];
}

/** Lists the exports that must exist before the panel bundle may load. */
export function requiredSteamGlobalExports(pkg: string): string[] {
  const contract = STEAM_GLOBAL_CONTRACT[pkg];
  if (!contract) return [];
  return Object.entries(contract.exports)
    .filter(([, kind]) => kind === 'required')
    .map(([name]) => name);
}

/** Reads a property without letting a hostile or lazy getter escape as an exception. */
export function safeReadProperty(target: unknown, key: PropertyKey): unknown {
  if (target === null || (typeof target !== 'object' && typeof target !== 'function')) {
    return undefined;
  }
  try {
    const descriptor = Object.getOwnPropertyDescriptor(target, key);
    if (descriptor) {
      if ('value' in descriptor) return descriptor.value;
      if (typeof descriptor.get === 'function') return descriptor.get.call(target);
      return undefined;
    }
    return (target as Record<PropertyKey, unknown>)[key];
  } catch {
    return undefined;
  }
}

/** Result of validating the runtime React globals against the required contract. */
export interface SteamGlobalsValidation {
  ok: boolean;
  missing: string[];
  reason?: string;
}

interface SteamGlobalsCandidate {
  react: unknown;
  reactDom: unknown;
  jsx: unknown;
}

function globalsCandidate(input: unknown): SteamGlobalsCandidate {
  const record = input as Record<string, unknown> | null | undefined;
  if (!record) return { react: undefined, reactDom: undefined, jsx: undefined };
  if ('SP_REACT' in record || 'SP_REACTDOM' in record || 'SP_JSX' in record) {
    return {
      react: safeReadProperty(record, 'SP_REACT'),
      reactDom: safeReadProperty(record, 'SP_REACTDOM'),
      jsx: safeReadProperty(record, 'SP_JSX'),
    };
  }
  return {
    react: safeReadProperty(record, 'react'),
    reactDom: safeReadProperty(record, 'reactDom'),
    jsx: safeReadProperty(record, 'jsx'),
  };
}

function missingRequired(
  pkg: string,
  globalKey: SteamGlobalKey,
  value: unknown,
  missing: string[],
): void {
  if (value === null || (typeof value !== 'object' && typeof value !== 'function')) {
    missing.push(globalKey);
    return;
  }
  for (const name of requiredSteamGlobalExports(pkg)) {
    if (typeof safeReadProperty(value, name) !== 'function') {
      missing.push(`${globalKey}.${name}`);
    }
  }
}

/**
 * Validates the runtime globals against the required React contract before the panel bundle is
 * loaded. Optional plugin-compatibility exports (such as `flushSync` or `hydrateRoot`) are never
 * required, and framework fragments must be coherent with React when both are present.
 */
export function validateSteamGlobals(input: unknown): SteamGlobalsValidation {
  const candidate = globalsCandidate(input);
  const missing: string[] = [];
  missingRequired('react', 'SP_REACT', candidate.react, missing);
  missingRequired('react-dom', 'SP_REACTDOM', candidate.reactDom, missing);
  missingRequired('react/jsx-runtime', 'SP_JSX', candidate.jsx, missing);

  const reactFragment = safeReadProperty(candidate.react, 'Fragment');
  const jsxFragment = safeReadProperty(candidate.jsx, 'Fragment');
  if (jsxFragment === undefined && reactFragment === undefined) {
    missing.push('SP_JSX.Fragment');
  } else if (
    jsxFragment !== undefined &&
    reactFragment !== undefined &&
    jsxFragment !== reactFragment
  ) {
    missing.push('SP_JSX.Fragment (incoherent with SP_REACT.Fragment)');
  }

  if (missing.length === 0) return { ok: true, missing };
  return {
    ok: false,
    missing,
    reason: `React contract is incomplete: missing ${missing.join(', ')}`,
  };
}
