/** Which tutorials the user has already seen; persisted by the native app in desktop-onboarding.json. */
export interface TutorialRecord {
  revision: number;
  completedAt: string;
  appVersion: string;
  /** The user dismissed the tutorial before the last page. */
  skipped?: boolean;
}

export type TutorialRecords = Record<string, TutorialRecord>;

export interface TutorialGate {
  id: string;
  revision: number;
  /** Highest app version that still shows this tutorial to users who have no record. */
  maxAppVersion?: string;
}

function parseVersion(version: string) {
  const [core, pre = ''] = version.trim().replace(/^v/i, '').split(/-(.+)/);
  return {
    core: core.split('.').map((part) => Number.parseInt(part, 10) || 0),
    pre: pre ? pre.split('.') : [],
  };
}

/** Semver-style ordering; a pre-release sorts below the same release. */
export function compareVersions(a: string, b: string): number {
  const left = parseVersion(a);
  const right = parseVersion(b);
  for (let i = 0; i < Math.max(left.core.length, right.core.length); i++) {
    const diff = (left.core[i] ?? 0) - (right.core[i] ?? 0);
    if (diff) return Math.sign(diff);
  }
  if (!left.pre.length || !right.pre.length) return Math.sign(right.pre.length - left.pre.length);
  for (let i = 0; i < Math.max(left.pre.length, right.pre.length); i++) {
    const x = left.pre[i];
    const y = right.pre[i];
    if (x === undefined) return -1;
    if (y === undefined) return 1;
    const numeric = /^\d+$/.test(x) && /^\d+$/.test(y);
    const diff = numeric ? Number(x) - Number(y) : x.localeCompare(y, 'en', { sensitivity: 'base' });
    if (diff) return Math.sign(diff);
  }
  return 0;
}

/** True when no record covers this tutorial revision and the build is not past `maxAppVersion`. */
export function shouldPlayTutorial(
  gate: TutorialGate,
  appVersion: string,
  records: TutorialRecords,
): boolean {
  if (gate.maxAppVersion && compareVersions(appVersion, gate.maxAppVersion) > 0) return false;
  const record = records[gate.id];
  return !record || record.revision < gate.revision;
}

/** Defensive parse of the native payload; malformed entries are ignored. */
export function parseTutorialRecords(value: unknown): TutorialRecords {
  if (typeof value !== 'object' || value === null) return {};
  const records: TutorialRecords = {};
  for (const [id, entry] of Object.entries(value as Record<string, unknown>)) {
    const record = entry as Partial<TutorialRecord> | null;
    if (typeof record?.revision !== 'number' || !Number.isFinite(record.revision)) continue;
    records[id] = {
      revision: record.revision,
      completedAt: typeof record.completedAt === 'string' ? record.completedAt : '',
      appVersion: typeof record.appVersion === 'string' ? record.appVersion : '',
      ...(record.skipped === true ? { skipped: true } : {}),
    };
  }
  return records;
}
