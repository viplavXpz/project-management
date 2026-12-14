/**
 * Every address that a message, a notice or an old bookmark carries still lands on the right thing
 * (redesign: "old addresses keep working"), signed in, and through sign-in for someone signed out.
 * The paths are those of `crates/notify/src/links.rs` and `domain::notify`, plus the pages that
 * moved: /brief, /delivery, /feedback, /versions, /projects, /admin/jobs, ...
 */
import { expect, test, type APIRequestContext, type Page } from '@playwright/test';
import { reviewFixture, seed, signInAs } from './review-helpers';
import { API, WEB } from './stack';

test.use({ baseURL: WEB });
// Each test opens some thirty addresses, signed out and then signed in: more than the default minute.
test.describe.configure({ timeout: 180_000 });

async function notice(request: APIRequestContext, to: string, project: string, target: string): Promise<string> {
	const res = await request.post(`${API}/api/test/notify/notice`, {
		data: { email: to, title: 'Something for you', project_id: project, target }
	});
	expect(res.ok(), await res.text()).toBeTruthy();
	return ((await res.json()) as { id: string }).id;
}

/** Signed out: to sign-in, which keeps the address (and its fragment, which only the browser has). */
async function keepsThroughSignIn(page: Page, path: string) {
	await page.context().clearCookies();
	await page.goto('about:blank');
	await page.goto(path);
	await expect(page, path).toHaveURL(/\/sign-in[?]return_to=/);
	const u = new URL(page.url());
	const [clean, hash] = path.split('#');
	expect(u.searchParams.get('return_to'), path).toBe(clean);
	expect(u.hash, path).toBe(hash ? `#${hash}` : '');
}

async function lands(page: Page, email: string, links: [string, RegExp][]) {
	for (const [path] of links) await keepsThroughSignIn(page, path);
	await signInAs(page, email);
	for (const [path, where] of links) {
		await page.goto('about:blank');
		const res = await page.goto(path);
		expect(res?.status(), path).toBe(200);
		await expect(page, path).toHaveURL(where);
		await page.locator('html[data-hydrated]').waitFor();
		await expect(page.getByRole('heading', { level: 1 }).first(), path).not.toHaveText(/not found|went wrong/i);
	}
}

test('links_of_messages_and_old_addresses_land_for_the_client', async ({ page, request }) => {
	await seed(request);
	const f = await reviewFixture(request, { state: 'addressed', kind: 'image' });
	const p = `/projects/${f.project_id}`;
	const email = f.client_lead!.email;
	const n = await notice(request, email, f.project_id, `${p}/versions/${f.next_version_id}`);
	await lands(page, email, [
		[`/n/${n}`, new RegExp(`${p}/versions/${f.next_version_id}$`)],
		['/n/home', new RegExp(`${p}$`)],
		['/projects', new RegExp(`${p}$`)],
		[`${p}`, new RegExp(`${p}$`)],
		[`${p}#plan`, new RegExp(`${p}#plan$`)],
		[`${p}#finals-withdrawn`, new RegExp(`${p}#finals-withdrawn$`)],
		[`${p}/versions/${f.version_id}`, new RegExp(`/versions/${f.version_id}$`)],
		[`${p}/versions/latest`, new RegExp(`/versions/${f.next_version_id}$`)],
		[`${p}/versions`, new RegExp(`${p}/versions$`)],
		[`${p}/brief`, new RegExp(`${p}/files#brief$`)],
		[`${p}/delivery`, new RegExp(`${p}/files#finals$`)],
		[`${p}/history`, new RegExp(`${p}/history$`)],
		['/settings/notifications', /\/settings\/notifications$/],
		['/notifications', /\/notifications$/]
	]);
	// The studio's board is not theirs, under any address.
	expect((await page.goto(`${p}/feedback`))?.status()).toBe(404);
});

test('links_of_messages_and_old_addresses_land_for_the_studio', async ({ page, request }) => {
	const s = await seed(request);
	const f = await reviewFixture(request, { state: 'sent', kind: 'image' });
	const p = `/projects/${f.project_id}`;
	const n = await notice(request, f.lead.email, f.project_id, `${p}/versions/${f.version_id}`);
	await lands(page, f.lead.email, [
		[`/n/${n}`, new RegExp(`${p}/versions/${f.version_id}$`)],
		['/n/home', new RegExp(`^${WEB}/$`)],
		// The sidebar's Projects opens a real list for everyone who has the item (a Lead too).
		['/projects', new RegExp(`^${WEB}/projects$`)],
		['/?filter=waiting', /[?]filter=waiting$/],
		[`${p}#plan`, new RegExp(`${p}#plan$`)],
		[`${p}#milestone-${f.milestone_id}`, new RegExp(`${p}[?]open=${f.milestone_id}`)],
		[`${p}#change-${f.milestone_id}`, new RegExp(`${p}#change-`)],
		[`${p}#studio-note-editor`, new RegExp(`${p}#studio-note-editor$`)],
		[`${p}/feedback`, new RegExp(`/versions/${f.version_id}[?]all=1$`)],
		[`${p}/versions`, new RegExp(`${p}/versions$`)],
		[`${p}/versions/latest`, new RegExp(`/versions/${f.version_id}$`)],
		[`${p}/brief`, new RegExp(`${p}/files#brief$`)],
		[`${p}/delivery`, new RegExp(`${p}/files#finals$`)],
		[`${p}/history`, new RegExp(`${p}/history$`)],
		['/schedule', /\/schedule/],
		['/my-work', /\/my-work$/]
	]);
	await lands(page, s.admin_email, [
		// The old addresses land on Settings (an Admin's first page there is People).
		['/admin', /\/settings\/people$/],
		['/admin/jobs', /\/settings\/health(#jobs)?$/],
		['/admin/notifications', /\/settings\/health(#notifications)?$/],
		['/admin/system', /\/settings\/health(#system)?$/],
		['/admin/roles', /\/settings\/roles$/],
		['/admin/people/invite', /\/settings\/people/]
	]);
	await lands(page, s.artist_email, [
		['/n/my-work', /\/my-work$/],
		['/my-work#item-x', /\/my-work#item-x$/],
		['/', /\/my-work$/]
	]);
});
