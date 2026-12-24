'use client';

import { useMemo, useState } from 'react';
import { buildInstallCommand, type InstallMode } from '@/lib/install';

type Mode = InstallMode;

export default function InstallSelector() {
  const [mode, setMode] = useState<Mode>('stable');
  const [pr, setPr] = useState('');
  const [version, setVersion] = useState('');
  const [full, setFull] = useState(false);
  const [copied, setCopied] = useState(false);
  const command = useMemo(
    () => buildInstallCommand(mode, pr, version, full),
    [mode, pr, version, full],
  );

  async function copy() {
    if (!command) return;
    await navigator.clipboard.writeText(command);
    setCopied(true);
    setTimeout(() => setCopied(false), 1600);
  }

  return (
    <div className="rounded-2xl border border-fd-border bg-fd-card p-6">
      <fieldset>
        <legend className="text-lg font-semibold">Choose an installation channel</legend>
        <div className="mt-4 grid gap-3 sm:grid-cols-2">
          {(
            [
              ['stable', 'Stable', 'Default channel with qualified releases.'],
              ['beta', 'Beta', 'Early access to the continuous prerelease channel.'],
              ['preview', 'PR Preview', 'A verified preview published for an approved PR.'],
              ['version', 'Exact version', 'Install a specific signed release version.'],
            ] as const
          ).map(([value, label, description]) => (
            <label
              key={value}
              className={`cursor-pointer rounded-xl border p-4 transition ${mode === value ? 'border-fd-primary bg-fd-accent' : 'border-fd-border'}`}
            >
              <input
                type="radio"
                name="install-mode"
                value={value}
                checked={mode === value}
                onChange={() => setMode(value)}
                className="sr-only"
              />
              <span className="block font-medium">{label}</span>
              <span className="mt-1 block text-sm text-fd-muted-foreground">{description}</span>
            </label>
          ))}
        </div>
      </fieldset>

      {mode === 'preview' && (
        <div className="mt-5 flex flex-col gap-3 sm:flex-row sm:items-end">
          <label className="flex-1 text-sm">
            <span className="mb-1 block font-medium">Pull request number</span>
            <input
              aria-label="Pull request number"
              inputMode="numeric"
              value={pr}
              onChange={(event) => setPr(event.target.value)}
              placeholder="123"
              className="w-full rounded-lg border border-fd-border bg-fd-background px-3 py-2"
            />
          </label>
          <label className="flex items-center gap-2 pb-2 text-sm">
            <input
              type="checkbox"
              checked={full}
              onChange={(event) => setFull(event.target.checked)}
            />
            Full preview
          </label>
        </div>
      )}

      {mode === 'version' && (
        <label className="mt-5 block text-sm">
          <span className="mb-1 block font-medium">Version</span>
          <input
            aria-label="Version"
            value={version}
            onChange={(event) => setVersion(event.target.value)}
            placeholder="v0.1.9"
            className="w-full rounded-lg border border-fd-border bg-fd-background px-3 py-2"
          />
        </label>
      )}

      {mode === 'preview' && (
        <p className="mt-3 text-xs text-fd-muted-foreground">
          The form validates syntax only. Availability, eligibility and authenticity are verified by
          the official preview mechanism.
        </p>
      )}

      <div className="mt-6 rounded-xl border border-fd-border bg-fd-background p-4">
        {command ? (
          <>
            <pre
              data-testid="install-command"
              className="overflow-x-auto text-sm whitespace-pre-wrap"
            >
              {command}
            </pre>
            <button
              type="button"
              onClick={copy}
              className="mt-4 rounded-lg bg-fd-primary px-4 py-2 text-sm font-medium text-fd-primary-foreground transition hover:opacity-90"
            >
              {copied ? 'Copied' : 'Copy installation command'}
            </button>
          </>
        ) : (
          <p role="alert" className="text-sm text-fd-primary">
            Enter a valid {mode === 'preview' ? 'positive PR number' : 'SemVer version'} to generate
            the command.
          </p>
        )}
      </div>
    </div>
  );
}
