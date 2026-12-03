import { expect, test, type Page } from '@playwright/test';
import { API, WEB } from './stack';
import { reviewFixture, seed, signInAs, type ReviewFixture } from './review-helpers';
import { chooseFrom, openMilestone, pickPeople, rowOf } from './studio-helpers';

// FIN-A: the questions asked before something is lost: someone's access to a project (STUDIO-2),
// the client's unsent drafts (RACE-3), comments the studio has not made (CLIENT-9). Also the
// WhatsApp opt-out with email muted (spec §9) and the list links of WhatsApp buttons (NOTIFY-8).
test.use({ baseURL: WEB });

async function open(page: Page, path: string) {
	await page.goto(path);
	await page.locator('html[data-hydrated]').waitFor();
}

const toast = (page: Page, text: string | RegExp) => page.getByTestId('toast').filter({ hasText: text });
const dialog = (page: Page, name: string | RegExp) => page.getByRole('dialog', { name });
const ACCESS = 'Before this changes: access ends';

async function cancel(page: Page) {
	await dialog(page, ACCESS).getByRole('button', { name: 'Cancel' }).click();
	await expect(dialog(page, ACCESS)).toBeHidden();
}

test('access_ends_is_asked_on_the_project_page', async ({ page, request }) => {
	const s = await seed(request);
	const project = s.project_visible as string;
	await signInAs(page, s.lead_email);
	const list: { id: string; name: string; planned_start: string }[] = await (
		await page.request.get(`/api/projects/${project}/milestones`)
	).json();
	const modelling = list.find((m) => m.name === 'Modelling')!;
	const people: { user_id: string; name: string }[] = await (
		await page.request.get(`/api/projects/${project}/assignable-people`)
	).json();
	const arjun = people.find((p) => p.name.startsWith('Arjun'))!;
	const base = `/api/projects/${project}/milestones/${modelling.id}`;
	const give = async () =>
		expect((await page.request.put(`${base}/assignees`, { data: { user_ids: [arjun.user_id] } })).status()).toBe(204);
	const members = async () =>
		(await (await page.request.get(`/api/projects/${project}/studio-people`)).text()).includes(arjun.user_id);
	// Arjun's only work on the project is this milestone.
	for (const m of list) {
		const res = await page.request.put(`/api/projects/${project}/milestones/${m.id}/assignees`, {
			data: { user_ids: [], accept_access_ends: true }
		});
		expect(res.status()).toBe(204);
	}
	await give();
	expect(await members()).toBe(true);
	await open(page, `/projects/${project}`);
	const row = rowOf(page, 'Modelling');

	// Taking him off in the row.
	await pickPeople(page, row, 'Modelling', [/Arjun/]);
	await expect(dialog(page, ACCESS)).toContainText('Arjun');
	await cancel(page);
	expect(await members()).toBe(true);
	await expect(row).toContainText('Arjun');

	// The first task goes to the milestone's person: nobody loses anything.
	const panel = await openMilestone(page, 'Modelling');
	await panel.getByRole('textbox', { name: 'New task' }).fill('Blocking');
	await panel.getByRole('button', { name: 'Add task' }).click();
	await expect(toast(page, 'Task added.')).toBeVisible();
	expect(await members()).toBe(true);

	// Taking the task from him: asked, cancelled (nothing saved), then agreed.
	const task = panel.getByTestId('task');
	const pick = async (name: RegExp) => {
		await task.getByRole('button', { name: /change Person on Blocking$/ }).click();
		await page.getByRole('dialog', { name: 'Person on Blocking' }).getByRole('button', { name }).click();
	};
	await expect(task).toContainText('Arjun');
	await pick(/Arjun/); // the same person again: nobody
	await expect(dialog(page, ACCESS)).toContainText('Arjun');
	await cancel(page);
	expect(await members()).toBe(true);
	await expect(task).toContainText('Arjun');
	await pick(/Arjun/);
	await dialog(page, ACCESS).getByRole('button', { name: 'Confirm and end access' }).click();
	await expect.poll(members).toBe(false);

	// Deleting the task.
	await pick(/Arjun/);
	await expect.poll(members).toBe(true);
	await chooseFrom(page, 'Blocking', 'Remove task');
	await dialog(page, /Remove the task/).getByRole('button', { name: 'Remove task' }).click();
	await expect(dialog(page, ACCESS)).toContainText('Arjun');
	await cancel(page);
	await expect(task).toHaveCount(1);

	// Deleting the milestone with it.
	await panel.getByRole('button', { name: 'Remove', exact: true }).click();
	await dialog(page, /Remove “Modelling”/).getByRole('button', { name: 'Remove milestone' }).click();
	await expect(dialog(page, ACCESS)).toContainText('Arjun');
	expect(await members()).toBe(true);
	await dialog(page, ACCESS).getByRole('button', { name: 'Confirm and end access' }).click();
	await expect(toast(page, 'Milestone removed.')).toBeVisible();
	await expect(row).toHaveCount(0);
	expect(await members()).toBe(false);
});

async function comment(page: Page, f: ReviewFixture, body: string) {
	const res = await page.request.post(`/api/projects/${f.project_id}/versions/${f.version_id}/comments`, {
		data: { item_id: f.items[0].item_id, body, anchor: { kind: 'point', x: 0.5, y: 0.5 } }
	});
	expect(res.status()).toBe(201);
	return ((await res.json()) as { id: string }).id;
}

test('discard_drafts_is_asked_before_sharing_a_newer_version', async ({ page, request }) => {
	await seed(request);
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.client_lead!.email);
	await comment(page, f, 'Not sent yet');
	await signInAs(page, f.lead.email);
	const made = await page.request.post(`/api/projects/${f.project_id}/versions`, {
		data: { milestone_id: f.milestone_id, kind: 'review', copy_items_from: f.version_id }
	});
	expect(made.status()).toBe(201);
	const next = ((await made.json()) as { id: string }).id;
	const shared = async () =>
		((await (await page.request.get(`/api/projects/${f.project_id}/versions/${next}`)).json()) as { visibility: string })
			.visibility;
	await open(page, `/projects/${f.project_id}/versions?open=${next}`);
	const ready = dialog(page, /^Share /);
	const share = async () => {
		await page.getByTestId('share-button').click();
		// Nothing changed in it yet: said before it goes.
		await expect(ready.getByTestId('unchanged')).toBeVisible();
		await ready.getByTestId('share-confirm').click();
	};
	const ask = dialog(page, 'The client is writing feedback');

	await share();
	await expect(ask).toContainText('those unsent comments are discarded');
	await ask.getByRole('button', { name: 'Wait for their feedback' }).click();
	await expect(page.getByText('Not shared: the client is still writing feedback')).toBeVisible();
	expect(await shared()).toBe('internal');
	await ready.getByRole('button', { name: 'Cancel' }).click();

	await share();
	await ask.getByRole('button', { name: 'Share and discard their comments' }).click();
	// A share waits a moment before it goes (5 minutes in production): the toast says it is going, and
	// the test runs the waiting shares at once.
	await expect(toast(page, /Going to |has it now/)).toBeVisible();
	expect((await page.request.post(`${API}/api/test/run-shares`)).ok()).toBeTruthy();
	expect(await shared()).toBe('shared');
	// The client's draft is gone, and the new version is the one to review.
	await signInAs(page, f.client_lead!.email);
	await open(page, `/projects/${f.project_id}/versions/${f.version_id}`);
	await expect(page.getByText('Not sent yet')).toHaveCount(0);
});

test('approve_warns_about_sent_comments_not_made', async ({ page, request }) => {
	await seed(request);
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	await signInAs(page, f.client_lead!.email);
	const id = await comment(page, f, 'Make the cap darker');
	const sent = await page.request.post(`/api/projects/${f.project_id}/versions/${f.version_id}/send-feedback`, {
		data: { drafts: [id] }
	});
	expect(sent.status()).toBe(200);
	await open(page, `/projects/${f.project_id}/versions/${f.version_id}`);
	const actions = page.getByTestId('review-actions');
	// After sending, approving is not the thing to do: it is in the bar's "...".
	const approve = async () => {
		await actions.getByRole('button', { name: 'More for Review' }).click();
		await page.getByRole('menuitem', { name: 'Approve this version' }).click();
	};
	await approve();
	const ask = dialog(page, /^Approve /);
	// M5: the one that will not be made, in its own words.
	await expect(ask.getByTestId('approve-missing')).toContainText('This will not be made:');
	await expect(ask.getByTestId('approve-missing')).toContainText('Make the cap darker');
	await ask.getByRole('button', { name: 'Go back' }).click();
	await expect(ask).toBeHidden();
	await approve();
	await ask.getByTestId('approve-confirm').click();
	await expect(actions).toContainText('Approved by you');
});

test('whatsapp_can_be_switched_off_while_email_is_muted', async ({ page, request }) => {
	await seed(request);
	const f = await reviewFixture(request, { state: 'shared', kind: 'image' });
	const client = f.client_lead!;
	const phone = `+9198${String(Date.now()).slice(-8)}`;
	const told = await request.post(`${API}/api/test/notify/informed`, { data: { email: client.email, phone } });
	expect(told.ok()).toBeTruthy();
	await signInAs(page, client.email);
	await open(page, '/settings/notifications');
	// The switches per topic are behind one press.
	await page.getByRole('button', { name: 'Choose topics' }).click();
	const mail = page.getByRole('switch', { name: 'Email for Decisions recorded for you' });
	await mail.click();
	await expect(mail).not.toBeChecked();
	await expect(page.getByText('Saved').first()).toBeVisible();
	const wa = page.getByRole('switch', { name: 'WhatsApp', exact: true });
	await wa.click();
	await expect(toast(page, 'WhatsApp is off')).toBeVisible();
	await expect(wa).not.toBeChecked();
	await expect(page.getByText('Nothing else can reach you, so these still come by email.')).toBeVisible();
	await expect(page.getByText('Decisions the studio records for you still come by email.')).toBeVisible();
});

test('whatsapp_list_links_open_the_lists', async ({ page, request }) => {
	const s = await seed(request);
	await page.goto('/n/home');
	await expect(page).toHaveURL(/\/sign-in/);
	await signInAs(page, s.client_email);
	await open(page, '/n/home');
	// The home of a client with one project is that project.
	await expect(page).toHaveURL(new RegExp(`^${WEB}/projects/[0-9a-f-]+$`));
	await signInAs(page, s.admin_email);
	await open(page, '/n/home');
	await expect(page).toHaveURL(`${WEB}/`);
	await signInAs(page, s.artist_email);
	await open(page, '/n/my-work');
	await expect(page).toHaveURL(`${WEB}/my-work`);
	expect((await page.goto('/n/constructor'))?.status()).toBe(404);
});
