/**
 * TEMPORARY (studio UI fixes, 24 Dec): screenshots of every main screen, per role, at 1366x768 and
 * 390x844, into test-results/ui-audit. Not a test: it fails at the end on purpose so CI keeps the
 * artifact. Removed after the audit.
 */
import { expect, test, type Page } from '@playwright/test';
import { appendFileSync, mkdirSync } from 'node:fs';
import path from 'node:path';
import { localOnly, signInAs } from './sales-helpers';
import { API, WEB } from './stack';
import { uxWorld, type UxWorld } from './ux-world';

test.use({ baseURL: WEB, actionTimeout: 8_000 });
test.describe.configure({ timeout: 30 * 60_000 });

const OUT = path.resolve('test-results', 'ui-fix-studio');
const SIZES = [
	{ name: 'd', width: 1366, height: 768 },
	{ name: 'm', width: 390, height: 844 }
] as const;

function note(line: string) {
	mkdirSync(OUT, { recursive: true });
	appendFileSync(path.join(OUT, 'notes.txt'), line + '\n');
}

function measure() {
	const root = document.documentElement;
	const vis = (e: Element) => {
		const s = getComputedStyle(e);
		const r = e.getBoundingClientRect();
		return s.display !== 'none' && s.visibility !== 'hidden' && r.width > 1 && r.height > 1;
	};
	const small: string[] = [];
	const short: string[] = [];
	for (const e of Array.from(document.querySelectorAll('button, a[href], [role="button"], input, select'))) {
		if (!vis(e)) continue;
		const r = e.getBoundingClientRect();
		const name = ((e as HTMLElement).innerText || e.getAttribute('aria-label') || '').trim().replace(/\s+/g, ' ').slice(0, 30);
		if (r.width < 24 || r.height < 24) small.push(`${e.tagName.toLowerCase()} "${name}" ${Math.round(r.width)}x${Math.round(r.height)}`);
		else if (e.tagName === 'BUTTON' && r.height < 34) short.push(`"${name}" h${Math.round(r.height)}`);
	}
	const tiny: string[] = [];
	const w = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
	while (w.nextNode()) {
		const p = w.currentNode.parentElement;
		const t = (w.currentNode.textContent ?? '').trim();
		if (!p || !t || !vis(p)) continue;
		const fs = parseFloat(getComputedStyle(p).fontSize);
		if (fs > 0 && fs < 12) tiny.push(`${fs}px "${t.slice(0, 24)}"`);
	}
	// Text cut by overflow (ellipsis or clipped).
	const clipped: string[] = [];
	for (const e of Array.from(document.querySelectorAll('body *'))) {
		const el = e as HTMLElement;
		if (!el.childElementCount && el.innerText && el.scrollWidth > el.clientWidth + 2 && vis(el)) {
			const s = getComputedStyle(el);
			if (s.overflow.includes('hidden') || s.textOverflow === 'ellipsis') clipped.push(`"${el.innerText.trim().slice(0, 40)}"`);
		}
	}
	return {
		sideways: root.scrollWidth > root.clientWidth + 1 ? `${root.scrollWidth}/${root.clientWidth}` : null,
		small: small.slice(0, 15),
		smallCount: small.length,
		short: short.slice(0, 15),
		tiny: Array.from(new Set(tiny)).slice(0, 10),
		clipped: clipped.slice(0, 10)
	};
}

class Walk {
	errors: string[] = [];
	constructor(
		public page: Page,
		public who: string,
		public size: string
	) {}
	async shot(name: string) {
		const file = `${this.who}-${this.size}-${name}.png`;
		const page = this.page;
		await page.waitForTimeout(350);
		await page.screenshot({ path: path.join(OUT, file), fullPage: true }).catch((e) => this.errors.push(`${file}: shot ${String(e).slice(0, 100)}`));
		const m = await page.evaluate(measure).catch(() => null);
		if (m) note(`${file} ${page.url().replace(WEB, '')} ${JSON.stringify(m)}`);
	}
	/** A window-only shot too (floating things in place). */
	async view(name: string) {
		const file = `${this.who}-${this.size}-${name}-view.png`;
		await this.page.screenshot({ path: path.join(OUT, file) }).catch(() => {});
	}
	async go(p: string) {
		await this.page.goto(p, { waitUntil: 'domcontentloaded' });
		await this.page.locator('html[data-hydrated]').waitFor({ timeout: 20_000 }).catch(() => {});
		await this.page.waitForLoadState('networkidle', { timeout: 6_000 }).catch(() => {});
	}
	async at(name: string, p: string, also?: () => Promise<void>) {
		try {
			await this.go(p);
			await this.shot(name);
			if (also) await also();
		} catch (e) {
			this.errors.push(`${name} (${p}): ${String(e).slice(0, 200)}`);
			await this.shot(`${name}-ERR`).catch(() => {});
		}
	}
	async step(name: string, fn: () => Promise<void>) {
		try {
			await fn();
		} catch (e) {
			this.errors.push(`${name}: ${String(e).slice(0, 200)}`);
			await this.shot(`${name}-ERR`).catch(() => {});
		}
	}
	done() {
		note(`== ${this.who}-${this.size} errors: ${JSON.stringify(this.errors)}`);
	}
}

async function start(page: Page, request: Parameters<typeof uxWorld>[0], size: (typeof SIZES)[number]) {
	mkdirSync(OUT, { recursive: true });
	await page.setViewportSize({ width: size.width, height: size.height });
	return uxWorld(request);
}

function weekAgo(today: string) {
	const [y, m, d] = today.split('-').map(Number);
	return new Date(Date.UTC(y, m - 1, d - 3)).toISOString().slice(0, 10);
}

for (const size of SIZES) {
	test(`fix admin studio ${size.name}`, async ({ page, context, request }) => {
		await localOnly(context);
		const world = await start(page, request, size);
		await signInAs(page, world.people.admin.email);
		const w = new Walk(page, 'admin', size.name);
		const p = world.detail.project;
		await w.at('projects', '/projects');
		await w.at('project', `/projects/${p}`, async () => w.view('project'));
		await w.at('project-history', `/projects/${p}/history`);
		await w.at('project-people', `/projects/${p}/people`);
		await w.at('project-client', `/projects/${world.detail.client_project}`);
		await w.at('review-room', `/projects/${world.detail.review_room.project_id}/versions/${world.detail.review_room.version_id}`, async () => w.view('review-room'));
		await w.at('schedule', '/schedule', async () => w.view('schedule'));
		await w.at('schedule-month', `/schedule?view=person&zoom=month&from=${weekAgo(world.today)}`, async () => w.view('schedule-month'));
		await w.at('schedule-project', `/schedule?view=project&zoom=month&from=${weekAgo(world.today)}`);
		await w.at('notifications', '/notifications');
		for (const s of ['roles', 'calendar', 'health', 'setup', 'notifications']) {
			await w.at(`settings-${s}`, `/settings/${s}`);
		}
		await w.at('settings-role', `/settings/roles/${world.detail.role}`);
		await w.at('settings-person-data', `/settings/people/${world.detail.studio_person}/data`);
		w.done();
	});

	test(`fix studio roles ${size.name}`, async ({ page, context, request }) => {
		await localOnly(context);
		const world = await start(page, request, size);
		const p = world.detail.project;
		const fix = (world.fixtures.my_work as { fix: { version: string } }).fix.version;

		await signInAs(page, world.people.lead_artist.email);
		let w = new Walk(page, 'lead', size.name);
		await w.at('home', '/');
		await w.at('my-work', '/my-work');
		await w.at('project', `/projects/${p}`);
		await w.at('review-room', `/projects/${p}/versions/${fix}`, async () => w.view('review-room'));
		await w.at('schedule', `/schedule?view=person&zoom=month&from=${weekAgo(world.today)}`);
		await w.at('schedule-week', `/schedule`, async () => w.view('schedule-week'));
		await w.at('notifications', '/notifications');
		w.done();

		await signInAs(page, world.people.artist.email);
		w = new Walk(page, 'artist', size.name);
		await w.at('project', `/projects/${p}`);
		await w.at('review-room', `/projects/${p}/versions/${fix}`, async () => w.view('review-room'));
		w.done();

		await signInAs(page, world.people.meera.email);
		w = new Walk(page, 'meera', size.name);
		await w.at('my-work', '/my-work', async () => w.view('my-work'));
		w.done();

		await signInAs(page, world.people.freelancer.email);
		w = new Walk(page, 'freelancer', size.name);
		await w.at('projects', '/projects');
		await w.step('first-project', async () => {
			const link = await page.locator('main a[href^="/projects/"]').first().getAttribute('href');
			if (link) await w.at('project', link);
		});
		w.done();

		await signInAs(page, world.people.client.email);
		w = new Walk(page, 'client', size.name);
		const cp = world.detail.client_project;
		await w.at('home', '/', async () => w.view('home'));
		await w.at('project', `/projects/${cp}`);
		await w.at('project-people', `/projects/${cp}/people`);
		await w.at('review-room', `/projects/${world.detail.client_review_room.project_id}/versions/${world.detail.client_review_room.version_id}`, async () => w.view('review-room'));
		await w.at('notifications', '/notifications');
		await w.at('settings-notifications', '/settings/notifications');
		w.done();
	});
}

test('zz keep the artifact', async () => {
	await new Promise((r) => setTimeout(r, 1000));
	expect(API, 'fails on purpose so CI keeps the screenshots').toBe('keep');
});
