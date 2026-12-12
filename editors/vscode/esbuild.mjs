// Bundles the extension into dist/extension.js (and, with --tests, the unit tests into
// out/). The checkout the extension is built from is recorded, so an installed
// extension still finds that checkout's debug and release builds of the server.
import { existsSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import * as esbuild from 'esbuild';

const here = dirname(fileURLToPath(import.meta.url));
const checkout = resolve(here, '..', '..');
const flags = new Set(process.argv.slice(2));
const production = flags.has('--production');

const common = {
  bundle: true,
  platform: 'node',
  target: 'node20',
  format: 'cjs',
  sourcemap: !production,
  minify: production,
  logLevel: 'info',
};

if (flags.has('--tests')) {
  await esbuild.build({
    ...common,
    entryPoints: ['test/timeline.test.ts'],
    outdir: 'out',
    external: ['vscode'],
  });
  await esbuild.build({
    ...common,
    entryPoints: { integration: 'test/integration/index.ts' },
    outdir: 'out',
    external: ['vscode'],
  });
} else {
  const options = {
    ...common,
    entryPoints: ['src/extension.ts'],
    outfile: 'dist/extension.js',
    external: ['vscode'],
    define: {
      BUILD_CHECKOUT: JSON.stringify(existsSync(resolve(checkout, 'Cargo.toml')) ? checkout : ''),
    },
  };
  if (flags.has('--watch')) {
    const context = await esbuild.context(options);
    await context.watch();
  } else {
    await esbuild.build(options);
  }
}
