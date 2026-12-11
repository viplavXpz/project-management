import { describe, expect, it } from 'vitest';
import { isPageAddress as match } from './page-address';

describe('the catch-all Not found claims page addresses only', () => {
	it('takes an address a page could have', () => {
		for (const p of ['no-such-page', 'projects/x/y', 'settings/people', 'admin/whatever', 'sales/people/123']) expect(match(p), p).toBe(true);
	});

	it('leaves the API, the app files, static folders, dev paths, hidden paths and files alone', () => {
		for (const p of [
			'api',
			'api/auth/google/start',
			'api/sales/google/connect',
			'_app/immutable/x.js',
			'vendor/x',
			'brand/logo',
			'node_modules/x',
			'src/lib/x',
			'@vite/client',
			'.well-known/security.txt',
			'favicon-32.png',
			'apple-touch-icon.png',
			'robots.txt',
			'projects/report.pdf'
		])
			expect(match(p), p).toBe(false);
	});
});
