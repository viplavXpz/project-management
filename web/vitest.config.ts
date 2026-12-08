import { fileURLToPath } from 'node:url';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vitest/config';

// Unit tests for pure TypeScript (D29): frame maths, CSP merge, part plan, uploader state. They
// run in Node without the SvelteKit plugin, so modules under test must not import `$app/*`.
// The Svelte plugin compiles runes in `.svelte.ts` modules (the walk-through runner).
export default defineConfig({
	plugins: [svelte({ configFile: false })],
	resolve: {
		alias: { $lib: fileURLToPath(new URL('./src/lib', import.meta.url)) }
	},
	test: {
		include: ['src/**/*.test.ts'],
		environment: 'node'
	}
});
