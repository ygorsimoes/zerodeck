/**
 * React error boundary isolating panel subtrees.
 *
 * A render failure shows the boundary label and error message instead of unmounting the whole QAM;
 * a changed `resetKey` clears the failure for the next selection or plugin generation.
 */

import { Component, createElement, type ReactNode } from 'react';

interface BoundaryState {
  error: Error | null;
}

/** Isolates a subtree that throws while rendering so the rest of the panel stays alive. */
export class PanelBoundary extends Component<
  { resetKey: string; label: string; testId: string; children?: ReactNode },
  BoundaryState
> {
  override state: BoundaryState = { error: null };

  static getDerivedStateFromError(error: Error): BoundaryState {
    return { error };
  }

  override componentDidUpdate(previous: { resetKey: string }): void {
    if (previous.resetKey !== this.props.resetKey && this.state.error) {
      this.setState({ error: null });
    }
  }

  override render(): ReactNode {
    if (this.state.error) {
      return createElement(
        'p',
        { className: 'zerodeck-qam-error', 'data-testid': this.props.testId },
        `${this.props.label}: ${this.state.error.message}`,
      );
    }
    return this.props.children;
  }
}
