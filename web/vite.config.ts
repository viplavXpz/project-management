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
			//
			// Media (D22): 'wasm-unsafe-eval' lets the uploader's hash-wasm and the 3D viewer's
			// Basis/meshopt decoders compile WebAssembly (it does not allow `eval`); `blob:` covers
			// their workers and locally made previews. The storage origin is NOT listed here: it
			// differs per environment, so `hooks.server.ts` adds `STORAGE_ORIGINS` at runtime to
			// media-src, img-src and connect-src (`$lib/server/csp.ts`).
			...(mode === 'production'
				? {
						csp: {
							mode: 'auto' as const,
							directives: {
								'default-src': ['self'],
								'script-src': ['self', 'wasm-unsafe-eval'],
								'worker-src': ['self', 'blob:'],
								'media-src': ['self', 'blob:'],
								// The sales phone dock's softphone talks to Exotel over this websocket.
								'connect-src': ['self', 'wss://voip.in1.exotel.com'],
								'img-src': ['self', 'data:', 'blob:'],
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
	// The TanStack packages ship Svelte files and rune modules (`.svelte.js`): Vite must compile
	// them, not leave them to Node (SSR then failed with ERR_MODULE_NOT_FOUND './createTable.svelte').
	ssr: { noExternal: ['@tanstack/svelte-table', '@tanstack/svelte-virtual', '@tanstack/svelte-store', '@tanstack/table-core'] },
	server: { proxy: { '/api': api } },
	preview: { proxy: { '/api': api } }
}));
