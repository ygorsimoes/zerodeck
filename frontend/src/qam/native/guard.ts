/** Bounded guard that stops retrying a structurally incompatible Steam build. */

export interface QamGuardOptions {
  maxFailures?: number;
}

export class QamGuard {
  private readonly maxFailures: number;
  private failures = 0;
  private blockedBuild?: string;

  constructor(options: QamGuardOptions = {}) {
    this.maxFailures = Math.max(1, options.maxFailures ?? 2);
  }

  canAttempt(build: string | undefined): boolean {
    return this.blockedBuild === undefined || this.blockedBuild !== build;
  }

  recordFailure(build: string | undefined): void {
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
  }
}
