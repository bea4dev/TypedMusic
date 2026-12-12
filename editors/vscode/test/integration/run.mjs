// Starts VS Code ($VSCODE: the Electron executable, not the `code` launcher, which
// returns at once; default `code`) with this extension in development
// mode and runs test/integration/index.ts in it, in a throwaway profile. Playback goes
// to ALSA's null device, so nothing is heard. Headless: run it under xvfb-run.
import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const extension = resolve(here, '..', '..');
const scratch = mkdtempSync(join(tmpdir(), 'typed-music-vscode-'));
const workspace = join(scratch, 'workspace');
const { mkdirSync } = await import('node:fs');
mkdirSync(workspace);

const result = spawnSync(
  process.env.VSCODE ?? 'code',
  [
    `--extensionDevelopmentPath=${extension}`,
    `--extensionTestsPath=${join(extension, 'out', 'integration.js')}`,
    `--user-data-dir=${join(scratch, 'user')}`,
    `--extensions-dir=${join(scratch, 'extensions')}`,
    '--disable-workspace-trust',
    '--skip-welcome',
    '--skip-release-notes',
    '--disable-gpu',
    '--ozone-platform=x11',
    workspace,
  ],
  { stdio: 'inherit', env: { ...process.env, TYPED_MUSIC_AUDIO_DEVICE: 'null', WAYLAND_DISPLAY: '' } },
);
rmSync(scratch, { recursive: true, force: true });
process.exit(result.status ?? 1);
