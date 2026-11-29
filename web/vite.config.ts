import adapter from '@sveltejs/adapter-node';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite';

// SvelteKit 3 is configured here (there is no svelte.config.js any more).
//
// The browser talks to one origin: `/api/*` is proxied to the Rust API (ruling R10). In
// production Caddy does the same job.
const api = process.env.API_BASE_URL ?? 'http://127.0.0.1:8080';

export default defineConfig(({ mode }) => ({
	plugins: [
		sveltekit({
			adapter: adapter(),
			// SvelteKit 3 removed `$lib`; this keeps the familiar alias (deprecated but supported).
			alias: { $lib: 'src/lib' },
			// Production only (the dev server needs inline scripts and a websocket for hot
			// reload). `auto` adds hashes for SvelteKit's own inline bootstrap script, so
			// `default-src 'self'` holds with no 'unsafe-inline' for scripts.
			...(mode === 'production'
				? {
						csp: {
							mode: 'auto' as const,
							directives: {
								'default-src': ['self'],
								'connect-src': ['self'],
								'img-src': ['self', 'data:'],
								'style-src': ['self', 'unsafe-inline'],
								'base-uri': ['self'],
								'form-action': ['self'],
								'frame-ancestors': ['none']
							}
						}
					}
				: {})
		})
	],
	server: { proxy: { '/api': api } },
	preview: { proxy: { '/api': api } }
}));
