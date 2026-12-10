import { expect, test, type Page } from '@playwright/test';
import { PROD_API } from './stack';
import { pickOption } from './controls';

// Task 15 (D22): the production build's Content-Security-Policy lets media come from exactly the
// configured storage origin, WebAssembly compile and blob: workers start, and nothing else.
// Runs only with playwright.prod.config.ts (STORAGE_ORIGINS=http://localhost:3900, the Garage
// container; the production smoke API, 8081 + E2E_PORT_OFFSET, stores media there).

const API = PROD_API;
const STORAGE = 'http://localhost:3900';
/** The same Garage under another origin string: the policy must refuse it. */
const OTHER = 'http://127.0.0.1:3900';

function directives(header: string): Map<string, string[]> {
	return new Map(
		header
			.split(';')
			.map((d) => d.trim().split(/\s+/))
			.filter((p) => p[0])
			.map(([name, ...values]) => [name.toLowerCase(), values])
	);
}

/** Records `securitypolicyviolation` events (from the first script on) and console errors. */
async function watchViolations(page: Page) {
	await page.addInitScript(() => {
		const w = window as unknown as { __csp: string[] };
		w.__csp = [];
		document.addEventListener('securitypolicyviolation', (e) =>
			w.__csp.push(`${e.effectiveDirective} ${e.blockedURI}`)
		);
	});
	const consoleErrors: string[] = [];
	page.on('console', (m) => {
		if (m.type() === 'error') consoleErrors.push(m.text());
	});
	return {
		consoleErrors,
		violations: () => page.evaluate(() => (window as unknown as { __csp: string[] }).__csp)
	};
}

test('prod_build_csp_header_allows_storage_media', async ({ page }) => {
	const res = await page.goto('/sign-in');
	expect(res?.status()).toBe(200);
	const header = res?.headers()['content-security-policy'] ?? '';
	const d = directives(header);
	for (const name of ['media-src', 'img-src', 'connect-src']) {
		expect(d.get(name), name).toContain(STORAGE);
	}
	expect(d.get('media-src')).toEqual(["'self'", 'blob:', STORAGE]);
	expect(d.get('img-src')).toEqual(["'self'", 'data:', 'blob:', STORAGE]);
	expect(d.get('connect-src')).toEqual(["'self'", 'wss://voip.in1.exotel.com', STORAGE]);
	expect(d.get('script-src')).toContain("'wasm-unsafe-eval'");
	expect(d.get('worker-src')).toEqual(["'self'", 'blob:']);
	expect(d.get('default-src')).toEqual(["'self'"]);
	// The storage origin is nowhere else, and nothing widens the policy.
	for (const name of ['script-src', 'worker-src', 'default-src', 'style-src']) {
		expect(d.get(name) ?? [], name).not.toContain(STORAGE);
	}
	const tokens = [...d.values()].flat();
	expect(tokens).not.toContain("'unsafe-eval'");
	expect(tokens.filter((t) => t.includes('*'))).toEqual([]);
	expect(d.get('script-src')).not.toContain("'unsafe-inline'");
});

test('prod_build_storage_media_loads_under_csp', async ({ page }) => {
	test.setTimeout(180_000);
	const seedRes = await page.request.post(`${API}/api/test/seed`);
	expect(seedRes.ok(), 'the test seed must succeed').toBeTruthy();
	const seed = (await seedRes.json()) as { admin_email: string; project_visible: string };
	const signIn = await page.request.post('/api/test/sign-in-as', {
		data: { email: seed.admin_email }
	});
	expect(signIn.ok()).toBeTruthy();
	const project = seed.project_visible;
	const files: Record<string, string> = {};
	for (const fixture of ['video', 'image', 'model']) {
		const r = await page.request.post('/api/test/media-fixture', {
			data: { project_id: project, fixture }
		});
		expect(r.ok(), `fixture ${fixture}: ${await r.text()}`).toBeTruthy();
		files[fixture] = ((await r.json()) as { file_id: string }).file_id;
	}

	const watch = await watchViolations(page);
	await page.goto('/');
	await page.locator('html[data-hydrated]').waitFor();

	// Everything below runs in the page, so the browser applies the page's real policy to each
	// load (media-src, img-src, connect-src, script-src for WebAssembly, worker-src).
	const result = await page.evaluate(
		async ({ project, files, other }) => {
			type Manifest = { sources: { url: string; rendition: string }[]; poster?: { url: string } | null };
			const manifest = async (id: string): Promise<Manifest> => {
				const r = await fetch(`/api/projects/${project}/files/${id}/media`, { cache: 'no-store' });
				if (!r.ok) throw new Error(`manifest ${id}: ${r.status}`);
				return r.json();
			};
			const timeout = <T>(p: Promise<T>, what: string) =>
				Promise.race([
					p,
					new Promise<T>((_, no) => setTimeout(() => no(new Error(`${what} timed out`)), 30_000))
				]);
			const out: Record<string, unknown> = {};

			// Video: the proxy plays to HAVE_FUTURE_DATA, cross-origin as the player loads it.
			const video = await manifest(files.video);
			const v = document.createElement('video');
			v.crossOrigin = 'anonymous';
			v.muted = true;
			v.playsInline = true;
			v.preload = 'auto';
			v.src = video.sources[0].url;
			document.body.append(v);
			await timeout(
				new Promise<void>((ok, no) => {
					v.addEventListener('canplay', () => ok(), { once: true });
					v.addEventListener('error', () => no(new Error(`video error ${v.error?.code}`)), { once: true });
				}),
				'video'
			);
			await v.play();
			out.videoReadyState = v.readyState;
			v.pause();

			// Image: the review rendition and the video poster.
			const image = await manifest(files.image);
			const loadImg = (src: string) =>
				timeout(
					new Promise<number>((ok, no) => {
						const img = new Image();
						img.crossOrigin = 'anonymous';
						img.onload = () => ok(img.naturalWidth);
						img.onerror = () => no(new Error(`image failed: ${src.split('?')[0]}`));
						img.src = src;
					}),
					'image'
				);
			out.imageWidth = await loadImg(image.sources[0].url);
			if (video.poster) out.posterWidth = await loadImg(video.poster.url);

			// GLB: the 3D viewer fetches it (connect-src).
			const model = await manifest(files.model);
			const glb = await (await fetch(model.sources[0].url)).arrayBuffer();
			out.glbMagic = new TextDecoder().decode(new Uint8Array(glb, 0, 4));

			// WebAssembly compiles ('wasm-unsafe-eval'): the smallest valid module.
			const wasm = await WebAssembly.compile(new Uint8Array([0, 97, 115, 109, 1, 0, 0, 0]));
			out.wasm = wasm instanceof WebAssembly.Module;

			// A blob: module worker starts (worker-src), as the uploader's and decoders' do.
			const url = URL.createObjectURL(
				new Blob(['postMessage("up")'], { type: 'text/javascript' })
			);
			out.worker = await timeout(
				new Promise<string>((ok, no) => {
					const w = new Worker(url, { type: 'module' });
					w.onmessage = (e) => ok(e.data);
					w.onerror = () => no(new Error('worker failed'));
				}),
				'worker'
			);

			// A real 20 MiB multipart upload: the part PUTs go to the storage origin.
			const size = 20 * 1024 * 1024;
			const bytes = new Uint8Array(size);
			for (let i = 0; i < size; i += 4096) bytes[i] = i & 0xff;
			const begin = await fetch(`/api/projects/${project}/uploads`, {
				method: 'POST',
				headers: { 'content-type': 'application/json' },
				body: JSON.stringify({ purpose: 'review', filename: 'csp-20mib.mov', size })
			});
			if (!begin.ok) throw new Error(`begin upload: ${begin.status} ${await begin.text()}`);
			const started = (await begin.json()) as { upload_id: string; part_bytes: number; parts: number };
			const numbers = Array.from({ length: started.parts }, (_, i) => i + 1);
			const signed = (await (
				await fetch(`/api/uploads/${started.upload_id}/parts`, {
					method: 'POST',
					headers: { 'content-type': 'application/json' },
					body: JSON.stringify({ parts: numbers })
				})
			).json()) as { parts: { number: number; url: string }[] };
			const puts: number[] = [];
			for (const part of signed.parts) {
				const from = (part.number - 1) * started.part_bytes;
				const put = await fetch(part.url, {
					method: 'PUT',
					body: bytes.slice(from, Math.min(size, from + started.part_bytes))
				});
				puts.push(put.status);
			}
			const done = await fetch(`/api/uploads/${started.upload_id}/complete`, {
				method: 'POST',
				headers: { 'content-type': 'application/json' },
				body: '{}'
			});
			out.upload = { parts: started.parts, puts, complete: done.status };

			// Control: the same store under an origin the policy does not list is refused.
			out.otherBlocked = await new Promise<boolean>((ok) => {
				const img = new Image();
				img.onload = () => ok(false);
				img.onerror = () => ok(true);
				img.src = `${other}/xperienz-dev/blocked.png`;
			});
			return out;
		},
		{ project, files, other: OTHER }
	);

	expect(result.videoReadyState as number).toBeGreaterThanOrEqual(3);
	expect(result.imageWidth as number).toBeGreaterThan(0);
	expect(result.glbMagic).toBe('glTF');
	expect(result.wasm).toBe(true);
	expect(result.worker).toBe('up');
	const upload = result.upload as { parts: number; puts: number[]; complete: number };
	expect(upload.parts).toBeGreaterThanOrEqual(2);
	expect(upload.puts).toEqual(Array(upload.parts).fill(200));
	expect(upload.complete).toBe(200);
	expect(result.otherBlocked).toBe(true);

	// Exactly one violation: the control load from the unlisted origin. Nothing else.
	const violations = await watch.violations();
	expect(violations).toEqual([`img-src ${OTHER}/xperienz-dev/blocked.png`]);
	const errors = watch.consoleErrors.filter((e) => !e.includes(OTHER));
	expect(errors).toEqual([]);
});

// The full product journey under the production policy: the review page's players (Task 17),
// the uploader component (Task 16) and the review page itself (Task 18). The browser-level
// checks above already prove each CSP entry; this re-runs them through the real UI.
test('prod_build_media_has_no_csp_violations', async ({ page }) => {
	test.setTimeout(240_000);
	const seedRes = await page.request.post(`${API}/api/test/seed`);
	expect(seedRes.ok(), 'the test seed must succeed').toBeTruthy();
	const seed = (await seedRes.json()) as { admin_email: string; project_visible: string };
	expect((await page.request.post('/api/test/sign-in-as', { data: { email: seed.admin_email } })).ok()).toBeTruthy();
	const project = seed.project_visible;
	const milestones = (await (await page.request.get(`/api/projects/${project}/milestones`)).json()) as {
		id: string;
		name: string;
	}[];
	const review = milestones.find((m) => m.name === 'Layout review')!;
	const created = await page.request.post(`/api/projects/${project}/versions`, {
		data: { milestone_id: review.id, kind: 'review' }
	});
	expect(created.status()).toBe(201);
	const version = (await created.json()) as { id: string; number: number };
	for (const [fixture, slot_name] of [
		['video', 'Hero 16:9'],
		['image', 'Still 07'],
		['model', 'Product 3D']
	]) {
		const r = await page.request.post('/api/test/media-fixture', {
			data: { project_id: project, version_id: version.id, fixture, slot_name }
		});
		expect(r.ok(), `fixture ${fixture}: ${await r.text()}`).toBeTruthy();
	}

	const watch = await watchViolations(page);
	// The review page (Task 18) with the players (Task 17).
	await page.goto(`/projects/${project}/versions/${version.id}`);
	await page.locator('html[data-hydrated]').waitFor();
	await page.getByRole('button', { name: 'Play' }).click();
	await expect
		.poll(() => page.evaluate(() => document.querySelector('video')?.readyState ?? 0), { timeout: 30_000 })
		.toBeGreaterThanOrEqual(3);
	await page.getByRole('button', { name: 'Pause' }).click();
	const strip = page.getByRole('navigation', { name: /Items in/ });
	await strip.getByRole('button', { name: /Still 07/ }).click();
	await expect(page.getByTestId('media-stage')).toHaveAttribute('data-kind', 'image');
	await expect
		.poll(() => page.evaluate(() => [...document.images].some((i) => i.complete && i.naturalWidth > 0 && i.closest('[data-testid="media-stage"]'))), {
			timeout: 30_000
		})
		.toBe(true);
	await strip.getByRole('button', { name: /Product 3D/ }).click();
	await expect(page.getByTestId('media-stage')).toHaveAttribute('data-kind', 'model');
	await expect(page.locator('[data-testid="media-stage"] canvas')).toBeVisible({ timeout: 30_000 });

	// One real 20 MiB upload through the uploader (Task 16) on the versions page.
	await page.goto(`/projects/${project}/versions`);
	await page.locator('html[data-hydrated]').waitFor();
	const add = page.getByTestId('milestone-versions').filter({ hasText: 'Layout review' });
	const size = 20 * 1024 * 1024;
	const buffer = Buffer.alloc(size, 5);
	buffer.write('\0\0\0\x18ftypisom', 0, 'latin1');
	await add.getByTestId('add-files-input').setInputFiles({ name: 'csp-20mib.mp4', mimeType: 'video/mp4', buffer });
	const sheet = page.getByTestId('add-files-sheet');
	await expect(sheet.getByTestId('add-files-start')).not.toHaveAttribute('aria-disabled', 'true', { timeout: 15_000 });
	await pickOption(sheet.getByTestId('file-target'), 'A new item');
	await sheet.getByTestId('item-name-input').fill('Upload check');
	await sheet.getByTestId('add-files-start').click();
	await expect(add.getByTestId('upload-row').first()).toHaveAttribute('data-state', /processing|ready/, {
		timeout: 120_000
	});

	expect(await watch.violations()).toEqual([]);
	expect(watch.consoleErrors).toEqual([]);
});
