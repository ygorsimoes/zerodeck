/** Surface adapter contracts for mounting the single ZeroDeck QAM panel. */

/** Minimal ReactDOM surface Steam exposes to the loader. */
interface SteamReactRoot {
  render(node: unknown): void;
  unmount?: () => void;
}

/** Minimal ReactDOM factory surface borrowed from Steam's `SP_REACTDOM` global. */
export interface SteamReactDom {
  createRoot?: (container: Element) => SteamReactRoot;
  createPortal?: (node: unknown, container: Element) => unknown;
}

/** A mount mechanism for the one QAM panel. */
export interface QamSurfaceAdapter {
  readonly surface: 'native' | 'overlay';
  mount(): boolean;
  unmount(): void;
  /** Records a React commit; a visibility callback never guesses it. */
  setMounted?(mounted: boolean): void;
}
