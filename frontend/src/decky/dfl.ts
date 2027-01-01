/**
 * Clean-room `window.DFL` surface for Decky plugin UI compatibility.
 *
 * Implements the common `@decky/ui` components with React elements and maps known but unsupported
 * Steam module lookups to explicit diagnostic failures. Unknown PascalCase exports render a
 * diagnostic placeholder instead of crashing the whole menu.
 */

import {
  Component,
  type ComponentType,
  createElement,
  type ReactNode,
  useEffect,
  useLayoutEffect,
  useRef,
} from 'react';
import { focusElement } from '../qam/focus.ts';
import { surfaceDocument } from '../qam/surface-context.ts';
import { useQuickAccessVisible } from './visibility.ts';

type Props = Record<string, unknown> & { children?: ReactNode };

/**
 * Host layer ladder: panel 10001, floating toggle 10002, in-panel dialog 10003, file picker 10004
 * and DFL plugin modal 10005. Plugin modals must stay above every ZeroDeck surface.
 */
const MODAL_Z_INDEX = 10005;
const MODAL_CONTROL_MIN_HEIGHT = 'var(--zd-control-min-height, 44px)';

const FOCUSABLE = [
  'button:not([disabled]):not([aria-disabled="true"]):not([hidden]):not([tabindex="-1"])',
  '[href]:not([aria-disabled="true"]):not([hidden]):not([tabindex="-1"])',
  'input:not([disabled]):not([aria-disabled="true"]):not([hidden]):not([tabindex="-1"])',
  'select:not([disabled]):not([aria-disabled="true"]):not([hidden]):not([tabindex="-1"])',
  'textarea:not([disabled]):not([aria-disabled="true"]):not([hidden]):not([tabindex="-1"])',
  '[tabindex]:not([tabindex="-1"]):not([disabled]):not([aria-disabled="true"]):not([hidden])',
].join(', ');

function isModalFocusTarget(element: HTMLElement | null | undefined): element is HTMLElement {
  if (!element || typeof element.focus !== 'function') return false;
  if (element.isConnected === false) return false;
  if (element.hasAttribute?.('disabled')) return false;
  if ((element as HTMLButtonElement).disabled === true) return false;
  if (element.getAttribute?.('aria-disabled') === 'true') return false;
  const view = element.ownerDocument?.defaultView;
  for (let node: HTMLElement | null = element; node; node = node.parentElement) {
    if (node.hidden === true || node.hasAttribute?.('hidden')) return false;
    if (node.getAttribute?.('aria-hidden') === 'true') return false;
    if (node.style?.display === 'none' || node.style?.visibility === 'hidden') return false;
    if (typeof view?.getComputedStyle === 'function') {
      const style = view.getComputedStyle(node);
      if (style.display === 'none' || style.visibility === 'hidden') return false;
    }
  }
  return true;
}

function modalFocusTargets(container: HTMLElement): HTMLElement[] {
  if (typeof container.querySelectorAll !== 'function') return [];
  return [...container.querySelectorAll<HTMLElement>(FOCUSABLE)].filter(isModalFocusTarget);
}

function firstModalFocusTarget(container: HTMLElement): HTMLElement | null {
  return modalFocusTargets(container)[0] ?? null;
}

interface ModalStackEntry {
  readonly root: HTMLElement;
  readonly content: HTMLElement;
}

/** Mounted DFL modals in open order; only the last (topmost) entry handles Escape/Back/Tab. */
const modalStack: ModalStackEntry[] = [];

function isTopModal(entry: ModalStackEntry): boolean {
  return modalStack[modalStack.length - 1] === entry;
}

function trapModalTab(event: KeyboardEvent, entry: ModalStackEntry): void {
  if (event.key !== 'Tab' || !isTopModal(entry)) return;
  event.preventDefault();
  event.stopPropagation();
  const controls = modalFocusTargets(entry.root);
  if (controls.length === 0) {
    focusElement(entry.content);
    return;
  }
  const active = entry.root.ownerDocument.activeElement as HTMLElement | null;
  const index = active ? controls.indexOf(active) : -1;
  const nextIndex = event.shiftKey
    ? index <= 0
      ? controls.length - 1
      : index - 1
    : index === -1 || index >= controls.length - 1
      ? 0
      : index + 1;
  const next = controls[nextIndex];
  if (next) focusElement(next);
}

const panelStyle = {
  background: 'rgba(0, 0, 0, 0.2)',
  borderRadius: '4px',
  marginBottom: '8px',
  padding: '8px',
} as const;

function PanelSection(props: Props): ReactNode {
  return createElement(
    'div',
    { className: 'zerodeck-panel-section', style: panelStyle },
    props.title ? createElement('div', { style: { fontWeight: 600 } }, String(props.title)) : null,
    props.children,
  );
}

function PanelSectionRow(props: Props): ReactNode {
  return createElement(
    'div',
    {
      className: 'zerodeck-panel-section-row',
      style: { display: 'flex', alignItems: 'center', gap: '8px', padding: '4px 0' },
    },
    props.children,
  );
}

function ButtonItem(props: Props): ReactNode {
  return createElement(
    'button',
    {
      type: 'button',
      className: 'zerodeck-button-item',
      disabled: Boolean(props.disabled),
      onClick: props.onClick as (() => void) | undefined,
      style: { cursor: 'pointer', padding: '6px 10px', minHeight: MODAL_CONTROL_MIN_HEIGHT },
    },
    props.children,
  );
}

function ToggleField(props: Props): ReactNode {
  return createElement(
    'label',
    {
      className: 'zerodeck-toggle-field',
      style: { display: 'flex', alignItems: 'center', gap: '8px' },
    },
    createElement('input', {
      type: 'checkbox',
      checked: Boolean(props.checked),
      disabled: Boolean(props.disabled),
      onChange: (event: { target: { checked: boolean } }) =>
        (props.onChange as ((checked: boolean) => void) | undefined)?.(event.target.checked),
    }),
    props.label ? createElement('span', null, String(props.label)) : null,
    props.children,
  );
}

function SliderField(props: Props): ReactNode {
  return createElement(
    'label',
    {
      className: 'zerodeck-slider-field',
      style: { display: 'flex', flexDirection: 'column', gap: '4px' },
    },
    props.label ? createElement('span', null, String(props.label)) : null,
    createElement('input', {
      type: 'range',
      min: Number(props.min ?? 0),
      max: Number(props.max ?? 100),
      step: Number(props.step ?? 1),
      value: Number(props.value ?? 0),
      disabled: Boolean(props.disabled),
      onChange: (event: { target: { value: string } }) =>
        (props.onChange as ((value: number) => void) | undefined)?.(Number(event.target.value)),
    }),
  );
}

function TextField(props: Props): ReactNode {
  return createElement(
    'label',
    { className: 'zerodeck-text-field', style: { display: 'flex', flexDirection: 'column' } },
    props.label ? createElement('span', null, String(props.label)) : null,
    createElement('input', {
      type: 'text',
      value: String(props.value ?? ''),
      placeholder: props.placeholder ? String(props.placeholder) : undefined,
      disabled: Boolean(props.disabled),
      onChange: (event: { target: { value: string } }) =>
        (props.onChange as ((value: string) => void) | undefined)?.(event.target.value),
    }),
  );
}

interface DropdownOption {
  data: unknown;
  label: string;
}

function Dropdown(props: Props): ReactNode {
  const options = (props.rgOptions as DropdownOption[] | undefined) ?? [];
  const selected = props.selectedOption as DropdownOption | undefined;
  return createElement(
    'label',
    { className: 'zerodeck-dropdown' },
    props.label ? createElement('span', null, String(props.label)) : null,
    createElement(
      'select',
      {
        value: selected ? String(selected.data) : '',
        onChange: (event: { target: { value: string } }) => {
          const option = options.find((candidate) => String(candidate.data) === event.target.value);
          if (option) (props.onChange as ((option: DropdownOption) => void) | undefined)?.(option);
        },
      },
      options.map((option) =>
        createElement(
          'option',
          { key: String(option.data), value: String(option.data) },
          option.label,
        ),
      ),
    ),
  );
}

function DropdownItem(props: Props): ReactNode {
  return createElement(
    'div',
    { className: 'zerodeck-dropdown-item', onClick: props.onClick as (() => void) | undefined },
    props.children,
  );
}

function checkboxChecked(props: Props): boolean {
  const value = props.checked ?? props.value ?? props.selected;
  return typeof value === 'boolean' ? value : false;
}

/** Returns the value a controlled checkbox should report after the user toggles it. */
export function nextCheckboxState(props: Props): boolean {
  return !checkboxChecked(props);
}

function DialogCheckbox(props: Props): ReactNode {
  return createElement(
    'label',
    {
      className: 'zerodeck-dialog-checkbox',
      style: { display: 'flex', alignItems: 'center', gap: '8px' },
    },
    createElement('input', {
      type: 'checkbox',
      checked: checkboxChecked(props),
      disabled: Boolean(props.disabled),
      onChange: () => {
        const onChange = (props.onChange ?? props.onClick) as
          | ((checked: boolean) => void)
          | undefined;
        onChange?.(nextCheckboxState(props));
      },
    }),
    props.label ? createElement('span', null, String(props.label)) : null,
    props.children,
    props.description
      ? createElement('span', { style: { opacity: 0.8 } }, String(props.description))
      : null,
  );
}

function DialogButton(props: Props): ReactNode {
  return createElement(
    'button',
    {
      type: 'button',
      disabled: Boolean(props.disabled),
      onClick: props.onClick as (() => void) | undefined,
      className: 'zerodeck-dialog-button',
      style: { minHeight: MODAL_CONTROL_MIN_HEIGHT },
    },
    props.children,
  );
}

function Field(props: Props): ReactNode {
  return createElement(
    'div',
    {
      className: 'zerodeck-field',
      style: { display: 'flex', flexDirection: 'column', gap: '2px' },
    },
    props.label ? createElement('span', { style: { opacity: 0.8 } }, String(props.label)) : null,
    props.children,
  );
}

function Focusable(props: Props): ReactNode {
  return createElement(
    'div',
    {
      className: 'zerodeck-focusable',
      role: 'button',
      tabIndex: 0,
      onClick: props.onClick as (() => void) | undefined,
      onKeyDown: (event: { key: string; repeat?: boolean; preventDefault?: () => void }) => {
        if (event.key === 'Enter' || event.key === ' ') {
          event.preventDefault?.();
          if (event.repeat === true) return;
          (props.onActivate as (() => void) | undefined)?.();
        }
      },
    },
    props.children,
  );
}

function ProgressBar(props: Props): ReactNode {
  const progress = Math.max(0, Math.min(1, Number(props.nProgress ?? 0)));
  return createElement(
    'div',
    { className: 'zerodeck-progress-bar', style: { background: '#333', height: '8px' } },
    createElement('div', {
      style: { background: '#1a9fff', height: '100%', width: `${progress * 100}%` },
    }),
  );
}

function Spinner(): ReactNode {
  return createElement('span', { className: 'zerodeck-spinner' }, '…');
}

function ModalRoot(props: Props): ReactNode {
  const rootRef = useRef<HTMLDivElement | null>(null);
  const contentRef = useRef<HTMLDivElement | null>(null);
  const onCancel =
    typeof props.onCancel === 'function' ? (props.onCancel as () => void) : undefined;
  const onCancelRef = useRef<(() => void) | undefined>(onCancel);
  onCancelRef.current = onCancel;
  useEffect(() => {
    const root = rootRef.current;
    if (!root) return;
    const content = contentRef.current ?? root;
    const doc = root.ownerDocument;
    const win = doc.defaultView;
    const previous = doc.activeElement as HTMLElement | null;
    const entry: ModalStackEntry = { root, content };
    modalStack.push(entry);
    const target = firstModalFocusTarget(root) ?? content;
    focusElement(target);
    const onKeyDown = (event: KeyboardEvent) => {
      if (!isTopModal(entry)) return;
      if (event.key === 'Tab') {
        trapModalTab(event, entry);
        return;
      }
      if (event.key !== 'Escape') return;
      const cancel = onCancelRef.current;
      if (!cancel) return;
      event.preventDefault();
      event.stopPropagation();
      if (event.repeat === true) return;
      cancel();
    };
    const onBack = (event: Event) => {
      if (!isTopModal(entry)) return;
      const cancel = onCancelRef.current;
      if (!cancel) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      cancel();
    };
    // Capture on the document/window so only the topmost modal handles Back/Escape before the
    // QAM panel and its Dialog focus contract apply to plugin modals too.
    doc.addEventListener('keydown', onKeyDown, true);
    win?.addEventListener('zerodeck:qam-back', onBack, true);
    return () => {
      const index = modalStack.lastIndexOf(entry);
      if (index >= 0) modalStack.splice(index, 1);
      doc.removeEventListener('keydown', onKeyDown, true);
      win?.removeEventListener('zerodeck:qam-back', onBack, true);
      if (previous && previous !== doc.body && isModalFocusTarget(previous)) {
        focusElement(previous);
      }
    };
  }, []);
  return createElement(
    'div',
    {
      ref: rootRef,
      className: 'zerodeck-modal-root',
      role: 'dialog',
      'aria-modal': 'true',
      'data-zd-dfl-modal': 'true',
      tabIndex: -1,
      style: {
        alignItems: 'center',
        background: 'rgba(0, 0, 0, 0.65)',
        display: 'flex',
        inset: 0,
        justifyContent: 'center',
        position: 'fixed',
        zIndex: MODAL_Z_INDEX,
      },
      onClick: (event: { target: unknown; currentTarget: unknown }) => {
        if (event.target === event.currentTarget) {
          onCancelRef.current?.();
        }
      },
    },
    createElement(
      'div',
      {
        ref: contentRef,
        tabIndex: -1,
        style: {
          background: '#1b2838',
          boxSizing: 'border-box',
          color: '#c6d4df',
          maxHeight: 'calc(100vh - 32px)',
          maxWidth: 'calc(100vw - 32px)',
          overflow: 'auto',
          padding: '16px',
        },
      },
      props.children,
    ),
  );
}

function ConfirmModal(props: Props): ReactNode {
  return createElement(
    ModalRoot,
    { onCancel: props.onCancel },
    props.strTitle ? createElement('h3', null, String(props.strTitle)) : null,
    props.strDescription ? createElement('p', null, String(props.strDescription)) : null,
    props.children,
    createElement(
      'div',
      { style: { display: 'flex', gap: '8px', justifyContent: 'flex-end' } },
      createElement(
        'button',
        {
          type: 'button',
          onClick: props.onCancel as (() => void) | undefined,
          style: { minHeight: MODAL_CONTROL_MIN_HEIGHT, padding: '6px 12px' },
        },
        String(props.strCancelButtonText ?? 'Cancel'),
      ),
      createElement(
        'button',
        {
          type: 'button',
          onClick: props.onOK as (() => void) | undefined,
          style: { minHeight: MODAL_CONTROL_MIN_HEIGHT, padding: '6px 12px' },
        },
        String(props.strOKButtonText ?? 'OK'),
      ),
    ),
  );
}

interface ErrorBoundaryState {
  error: Error | null;
}

class ErrorBoundary extends Component<{ children?: ReactNode }, ErrorBoundaryState> {
  override state: ErrorBoundaryState = { error: null };

  static getDerivedStateFromError(error: Error): ErrorBoundaryState {
    return { error };
  }

  override render() {
    if (this.state.error) {
      return createElement(
        'div',
        { className: 'zerodeck-plugin-error' },
        `[ZeroDeck] plugin render failed: ${this.state.error.message}`,
      );
    }
    return this.props.children ?? null;
  }
}

function DiagnosticExport(props: Props & { exportName: string }): ReactNode {
  return createElement(
    'div',
    {
      className: 'zerodeck-unsupported-export',
      style: { border: '1px solid #b26a00', padding: '8px' },
    },
    `[ZeroDeck] @decky/ui export "${props.exportName}" is not implemented by this clean-room runtime.`,
    props.children,
  );
}

/** Known Steam module exports that are intentionally unresolved in this clean-room build. */
const KNOWN_STEAM_MODULE_EXPORTS = new Set([
  'Router',
  'SteamClient',
  'SteamUIStore',
  'FocusNavController',
  'GamepadUI',
  'MainMenu',
  'QuickAccessMenu',
]);

/**
 * Returns a callable diagnostic placeholder instead of a Steam symbol. The plugin keeps loading,
 * and an attempt to use the unresolved export fails with an explicit message.
 */
function unavailableDflFinder(feature: string): () => never {
  return () => {
    throw new Error(
      `[ZeroDeck] DFL.${feature} is not implemented by this clean-room runtime; ` +
        'the plugin must be reported in the strict harness.',
    );
  };
}

const dflBase: Record<string, unknown> = {
  ButtonItem,
  ConfirmModal,
  DialogButton,
  DialogCheckbox,
  Dropdown,
  DialogButtonPrimary: DialogButton,
  DialogButtonSecondary: DialogButton,
  DropdownItem,
  ErrorBoundary,
  Field,
  Focusable,
  ModalRoot,
  PanelSection,
  PanelSectionRow,
  ProgressBar,
  SliderField,
  Spinner,
  SteamSpinner: Spinner,
  TextField,
  ToggleField,
  staticClasses: new Proxy({}, { get: (_target, key) => `zerodeck-${String(key)}` }),
  quickAccessMenuClasses: new Proxy({}, { get: (_target, key) => `zerodeck-qam-${String(key)}` }),
  vrDashboardClasses: new Proxy({}, { get: (_target, key) => `zerodeck-vr-${String(key)}` }),
  joinClassNames: (...names: unknown[]) => names.filter(Boolean).join(' '),
  sleep: (milliseconds: number) =>
    new Promise<void>((resolve) => setTimeout(resolve, milliseconds)),
  showModal,
  useQuickAccessVisible,
  findModule: () => unavailableDflFinder('findModule'),
  findModuleByExport: (name: unknown) =>
    typeof name === 'string' && KNOWN_STEAM_MODULE_EXPORTS.has(name)
      ? unavailableDflFinder(`findModuleByExport(${name})`)
      : undefined,
  findModuleExport: () => unavailableDflFinder('findModuleExport'),
  findModuleChild: () => unavailableDflFinder('findModuleChild'),
  findAllModules: () => [],
  findScope: () => unavailableDflFinder('findScope'),
  findVar: () => unavailableDflFinder('findVar'),
  createModuleMapping: () => new Map(),
  createScopeMapping: () => new Map(),
  createVarMapping: () => new Map(),
};

/** Stubs retained for module compatibility but not implemented by this runtime. */
const UNIMPLEMENTED_DFL_EXPORTS = new Set([
  'findModule',
  'findModuleByExport',
  'findModuleExport',
  'findModuleChild',
  'findAllModules',
  'findScope',
  'findVar',
  'createModuleMapping',
  'createScopeMapping',
  'createVarMapping',
]);

/** Whether an export is implemented here (not a diagnostic fallback or unresolved stub). */
export function isKnownDflExport(name: string): boolean {
  return Object.hasOwn(dflBase, name) && !UNIMPLEMENTED_DFL_EXPORTS.has(name);
}

/**
 * Clean-room `window.DFL` surface for plugins built with `@decky/rollup`. Unknown PascalCase exports
 * resolve to a diagnostic component so one missing component cannot crash the whole menu.
 */
export const DFL: Record<string, unknown> = new Proxy(dflBase, {
  get(target, property) {
    if (Reflect.has(target, property)) return Reflect.get(target, property);
    if (typeof property === 'string' && /^[A-Z]/.test(property)) {
      return (props: Props) => createElement(DiagnosticExport, { ...props, exportName: property });
    }
    return undefined;
  },
});

/** Handle returned by {@link showModal}; calling `Close` unmounts and removes its host. */
export type ModalRef = { Close: () => void };

interface SteamReactDom {
  createRoot?: (container: Element) => { render: (node: ReactNode) => void; unmount: () => void };
}

interface ModalHostRecord {
  readonly owner: object | undefined;
  close: () => void;
}

const openModalHosts = new Set<ModalHostRecord>();

/**
 * Plugin attempts whose rendered content may open modals, in render order. The topmost mounted
 * or scoped owner captures `showModal` calls so attempt teardown only closes its own hosts.
 */
const mountedModalOwners: object[] = [];
const scopedModalOwners: object[] = [];

function rememberMountedModalOwner(owner: object): void {
  const index = mountedModalOwners.indexOf(owner);
  if (index >= 0) mountedModalOwners.splice(index, 1);
  mountedModalOwners.push(owner);
}

function forgetMountedModalOwner(owner: object): void {
  const index = mountedModalOwners.lastIndexOf(owner);
  if (index >= 0) mountedModalOwners.splice(index, 1);
}

/** Owner of the plugin UI currently handling a modal action, when known. */
function currentDflModalOwner(): object | undefined {
  return (
    scopedModalOwners[scopedModalOwners.length - 1] ??
    mountedModalOwners[mountedModalOwners.length - 1]
  );
}

/** Runs a synchronous plugin callback with an explicit modal host owner. */
export function runWithDflModalOwner<T>(owner: object | undefined, run: () => T): T {
  if (!owner) return run();
  scopedModalOwners.push(owner);
  try {
    return run();
  } finally {
    scopedModalOwners.pop();
  }
}

/**
 * Associates plugin content with the attempt that owns modals opened from its UI.
 *
 * Owners register in a layout effect after commit: a render that throws or is discarded never
 * registers, and unmount clears the registration. Calling `showModal` during React render is
 * therefore unsupported (factory-time and event-handler calls are owned through
 * `runWithDflModalOwner` or the committed scope).
 */
function PluginModalOwnerScope(props: { owner: object; children?: ReactNode }): ReactNode {
  const { owner, children } = props;
  useLayoutEffect(() => {
    rememberMountedModalOwner(owner);
    return () => forgetMountedModalOwner(owner);
  }, [owner]);
  return children ?? null;
}

function isReactElementNode(value: unknown): boolean {
  return typeof value === 'object' && value !== null && '$$typeof' in value;
}

/** Wraps a rendered plugin content node with its attempt's modal ownership scope. */
export function bindPluginModalOwner(owner: object, content: unknown): unknown {
  if (!isReactElementNode(content)) return content;
  return createElement(PluginModalOwnerScope, { owner }, content as ReactNode);
}

/**
 * Host wrapper for a Steam-rooted modal. Focus capture/restore and the Tab trap live only in
 * {@link ModalRoot}, so the host never overrides the modal's own focus target.
 */
function ModalHost(props: Props): ReactNode {
  return createElement(
    'div',
    {
      className: 'zerodeck-modal-host-frame',
      'data-zd-modal-host': 'true',
      tabIndex: -1,
    },
    props.children,
  );
}

/** Opens a modal using Steam's own ReactDOM, falling back with an explicit error. */
export function showModal(element: ReactNode): ModalRef {
  const reactDom = (globalThis as { SP_REACTDOM?: SteamReactDom }).SP_REACTDOM;
  if (!reactDom?.createRoot) {
    throw new Error('[ZeroDeck] Steam ReactDOM is not available for showModal');
  }
  const document = surfaceDocument();
  const container = document.createElement('div');
  container.className = 'zerodeck-modal-host';
  document.body.appendChild(container);
  const root = reactDom.createRoot(container);
  let closed = false;
  const record: ModalHostRecord = { owner: currentDflModalOwner(), close: () => {} };
  const close = () => {
    if (closed) return;
    closed = true;
    openModalHosts.delete(record);
    root.unmount();
    container.remove();
  };
  record.close = close;
  openModalHosts.add(record);
  root.render(createElement(ModalHost, null, element));
  return { Close: close };
}

/**
 * Closes modal hosts opened through `showModal`. With an owner, only that plugin attempt's hosts
 * are unmounted; without an owner, every host is closed (backward-compatible whole-surface path).
 */
export function closeDflModalHosts(owner?: object): void {
  for (const record of [...openModalHosts]) {
    if (owner === undefined || record.owner === owner) record.close();
  }
  if (owner === undefined) openModalHosts.clear();
}

/** The component type plugin bundles receive for `react` externalized to `SP_REACT`. */
export type DflComponent = ComponentType<Props>;
