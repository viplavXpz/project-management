// Builds the viewer core (`model/core.ts` + `looks.ts`, three.js included) as one ES module for the
// render service (`deploy/render`): `node scripts/build-viewer-core.mjs [outDir]` writes
// `viewer-core.js` and the Basis transcoder (`vendor/basis/`) to `outDir` (default
// `../deploy/render/dist`). The same source the browser bundles, so a poster is drawn by the code
// that shows the model.
import { copyFileSync, mkdirSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { build } from 'vite';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
const out = resolve(process.argv[2] ?? join(web, '..', 'deploy', 'render', 'dist'));

await build({
	root: web,
	configFile: false,
	logLevel: 'warn',
	// The viewer code imports through SvelteKit's `$lib` alias, which this standalone build lacks.
	resolve: { alias: { $lib: join(web, 'src', 'lib') } },
	build: {
		outDir: out,
		emptyOutDir: true,
		target: 'es2022',
		minify: true,
		lib: {
			entry: join(web, 'src/lib/media/model/render-entry.ts'),
			formats: ['es'],
			fileName: () => 'viewer-core.js'
		}
	}
});

const basis = join(out, 'vendor', 'basis');
mkdirSync(basis, { recursive: true });
for (const name of ['basis_transcoder.js', 'basis_transcoder.wasm']) {
	copyFileSync(join(web, 'node_modules', 'three', 'examples', 'jsm', 'libs', 'basis', name), join(basis, name));
}
console.log(`build-viewer-core: ${out}`);
