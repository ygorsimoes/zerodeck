/** Bounded guard that stops retrying a structurally incompatible Steam build. */

export interface QamGuardOptions {
  maxFailures?: number;
}

export class QamGuard {
  private readonly maxFailures: number;
  private failures = 0;
  private blockedBuild?: string;
  private build?: string;

  constructor(options: QamGuardOptions = {}) {
    this.maxFailures = Math.max(1, options.maxFailures ?? 2);
  }

  /** Resets bounded history whenever the observed Steam build identity changes. */
  private observeBuild(build: string | undefined): void {
    if (build === undefined || build === this.build) return;
    this.build = build;
    this.failures = 0;
    this.blockedBuild = undefined;
  }

  canAttempt(build: string | undefined): boolean {
    this.observeBuild(build);
    return this.blockedBuild === undefined || this.blockedBuild !== build;
  }

  recordFailure(build: string | undefined): void {
    this.observeBuild(build);
    this.failures += 1;
    if (this.failures >= this.maxFailures && build !== undefined) {
      this.blockedBuild = build;
    }
  }

  recordSuccess(): void {
    this.failures = 0;
  }

  reset(): void {
    this.failures = 0;
    this.blockedBuild = undefined;
    this.build = undefined;
  }
}
