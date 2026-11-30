/**
 * three.js must stay in the 3D chunk (Task 17): no route's initial JavaScript, the review pages
 * included, may contain it. This reads the Vite manifest of the last `npm run build` and walks
 * every entry's static imports; it is skipped when there is no build output (run `npm run build`
 * first; CI builds before testing).
 */
import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

interface Chunk {
	file: string;
	src?: string;
	isEntry?: boolean;
	imports?: string[];
	dynamicImports?: string[];
}

const client = fileURLToPath(new URL('../../../.svelte-kit/output/client', import.meta.url));
const manifestPath = join(client, '.vite', 'manifest.json');
const built = existsSync(manifestPath);

/** three.js's core sets `window.__THREE__`; the string is in whichever chunk holds it. */
const THREE_MARK = '__THREE__';

function closure(manifest: Record<string, Chunk>, key: string, seen = new Set<string>()): Set<string> {
	if (seen.has(key)) return seen;
	seen.add(key);
	for (const dep of manifest[key]?.imports ?? []) closure(manifest, dep, seen);
	return seen;
}

function containsThree(manifest: Record<string, Chunk>, key: string): boolean {
	return [...closure(manifest, key)].some((k) =>
		readFileSync(join(client, manifest[k].file), 'utf8').includes(THREE_MARK)
	);
}

// F-13: in CI the build always runs first, so a missing manifest is a failure there, never a
// silent skip. Locally (no `CI`) the check is skipped until `npm run build` has run.
const inCi = !!process.env.CI;

describe.runIf(inCi && !built)('client chunks in CI', () => {
	it('has the build output to check', () => {
		expect(built, `no Vite manifest at ${manifestPath}: run \`npm run build\` before the unit tests`).toBe(true);
	});
});

describe.skipIf(!built)('client chunks', () => {
	const manifest = built ? (JSON.parse(readFileSync(manifestPath, 'utf8')) as Record<string, Chunk>) : {};

	it('three.js is only in the dynamically imported 3D viewer core', () => {
		const core = 'src/lib/media/model/core.ts';
		expect(manifest[core], 'the viewer core is its own chunk').toBeDefined();
		expect(containsThree(manifest, core)).toBe(true);

		const entries = Object.keys(manifest).filter((k) => manifest[k].isEntry);
		expect(entries.length).toBeGreaterThan(1);
		const offenders = entries.filter((k) => containsThree(manifest, k));
		expect(offenders).toEqual([]);
		// And some route really does load the core on demand (the media stage). The dynamic
		// import may sit in a chunk the route shares with others, so look through each entry's
		// static imports, not only the entry itself.
		const loadsCore = (k: string) =>
			[...closure(manifest, k)].some((c) => manifest[c].dynamicImports?.includes(core));
		expect(entries.some(loadsCore)).toBe(true);
	});
});
