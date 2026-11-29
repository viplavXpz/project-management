import adapter from '@sveltejs/adapter-node';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite';

// SvelteKit 3 is configured here (there is no svelte.config.js any more).
//
// The browser talks to one origin: `/api/*` is proxied to the Rust API (ruling R10). In
// production Caddy does the same job.
const api = process.env.API_BASE_URL ?? 'http://127.0.0.1:8080';

export default defineConfig({
	plugins: [sveltekit({
			adapter: adapter(),
			// SvelteKit 3 removed `$lib`; this keeps the familiar alias (deprecated but supported).
			alias: { $lib: 'src/lib' }
		})],
	server: { proxy: { '/api': api } },
	preview: { proxy: { '/api': api } }
});
