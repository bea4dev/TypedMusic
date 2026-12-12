// Finding the `typed-music` binary the language server runs as.

import { accessSync, constants, statSync } from 'node:fs';
import { delimiter, isAbsolute, join, resolve } from 'node:path';

const NAME = process.platform === 'win32' ? 'typed-music.exe' : 'typed-music';

function executable(path: string): boolean {
  try {
    if (!statSync(path).isFile()) {
      return false;
    }
    accessSync(path, constants.X_OK);
    return true;
  } catch {
    return false;
  }
}

/** Where to look, in order: the checkouts' debug builds, then their release builds. */
export function buildCandidates(checkouts: readonly string[]): string[] {
  const roots = [...new Set(checkouts.filter((checkout) => checkout !== ''))];
  return [
    ...roots.map((root) => join(root, 'target', 'debug', NAME)),
    ...roots.map((root) => join(root, 'target', 'release', NAME)),
  ];
}

/**
 * The binary: `setting` if given (a path, or a name looked up on `PATH`), else the
 * debug build of a checkout, its release build, or `typed-music` on `PATH`.
 */
export function findServer(setting: string, checkouts: readonly string[], home: string): string | undefined {
  const onPath = (name: string): string | undefined =>
    (process.env.PATH ?? '')
      .split(delimiter)
      .filter((dir) => dir !== '')
      .map((dir) => join(dir, name))
      .find(executable);

  const given = setting.trim().replace(/^~(?=$|[\\/])/, home);
  if (given !== '') {
    if (isAbsolute(given) || given.includes('/') || given.includes('\\')) {
      const path = resolve(given);
      return executable(path) ? path : undefined;
    }
    return onPath(given);
  }
  return buildCandidates(checkouts).find(executable) ?? onPath(NAME);
}
