// Run while the web image is built: every package the built server imports must be in the image.
// adapter-node leaves package.json "dependencies" outside the bundle, so a missing one answers 500
// only on the pages that use it.
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const declared = Object.keys(JSON.parse(readFileSync('package.json', 'utf8')).dependencies ?? {});
const missing = new Map();
let files = 0;
for (const entry of readdirSync('build', { recursive: true, withFileTypes: true })) {
	if (!entry.isFile() || !entry.name.endsWith('.js')) continue;
	const path = join(entry.parentPath, entry.name);
	if (path.startsWith(join('build', 'client'))) continue;
	files++;
	const code = readFileSync(path, 'utf8');
	for (const [, name] of code.matchAll(/(?:\bfrom\s*|\bimport\s*\(?\s*)["']([^"'./][^"'\n]*)["']/g)) {
		// The app's own packages (SvelteKit's optional ones, like @opentelemetry/api, may be absent).
		if (!declared.some((d) => name === d || name.startsWith(`${d}/`))) continue;
		try {
			import.meta.resolve(name, pathToFileURL(path).href);
			await import(name).catch((e) => {
				if (e?.code === 'ERR_MODULE_NOT_FOUND') throw e;
			});
		} catch {
			missing.set(name, path);
		}
	}
}
if (files === 0 || declared.length === 0) throw new Error('nothing to check: no server files or no dependencies');
for (const [name, path] of missing) console.error(`missing package ${name} (imported by ${path})`);
console.log(`web-check-packages: ${files} server files, ${missing.size} missing packages`);
process.exit(missing.size === 0 ? 0 : 1);
