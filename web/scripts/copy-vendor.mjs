// Copies the Basis Universal (KTX2) transcoder from the pinned `three` package into
// `static/vendor/basis/`, so the 3D viewer loads it from our own origin (strict CSP, no CDN).
// Run by `npm run dev` and `npm run build` (not a postinstall hook). The copies are git-ignored:
// they always match the installed `three` version.
//
// The Meshopt decoder is not copied: `model/core.ts` imports it from the same package, so Vite
// bundles it (hashed, same origin) into the 3D chunk.
import { copyFileSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const web = join(dirname(fileURLToPath(import.meta.url)), '..');
const three = join(web, 'node_modules', 'three');
const { version } = JSON.parse(readFileSync(join(three, 'package.json'), 'utf8'));
const pinned = JSON.parse(readFileSync(join(web, 'package.json'), 'utf8')).dependencies.three;
if (version !== pinned) {
	console.error(`copy-vendor: installed three ${version} does not match the pin ${pinned}; run npm ci`);
	process.exit(1);
}

const out = join(web, 'static', 'vendor', 'basis');
mkdirSync(out, { recursive: true });
for (const name of ['basis_transcoder.js', 'basis_transcoder.wasm']) {
	copyFileSync(join(three, 'examples', 'jsm', 'libs', 'basis', name), join(out, name));
}
writeFileSync(join(out, 'VERSION'), `three ${version}\n`);
console.log(`copy-vendor: basis transcoder from three ${version} -> static/vendor/basis/`);
