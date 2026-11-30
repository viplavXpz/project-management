import { fileURLToPath } from 'node:url';
import { defineConfig } from 'vitest/config';

// Unit tests for pure TypeScript (D29): frame maths, CSP merge, part plan, uploader state. They
// run in Node without the SvelteKit plugin, so modules under test must not import `$app/*`.
export default defineConfig({
	resolve: {
		alias: { $lib: fileURLToPath(new URL('./src/lib', import.meta.url)) }
	},
	test: {
		include: ['src/**/*.test.ts'],
		environment: 'node'
	}
});
