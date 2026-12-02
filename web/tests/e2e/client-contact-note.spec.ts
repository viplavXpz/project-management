/**
 * Plan 6 S2: the project's client contact and "Also send to the client" on the studio note.
 * Seed: Lead Lena, Admin Asha, client lead Riya (on KES-1 "Alpha"), project KES-2 "Beta" with no
 * client login. The e2e API runs with CLIENT_NOTIFICATIONS=on (playwright.config.ts).
 *
 * Owner decision (1 Dec 2026): the client sees the contact's name and an Email button only, no
 * WhatsApp button, and no WhatsApp number is set anywhere.
 *
 * The client-side checks need the card mounted on the client project page, which is Step 7 of
 * the slice (after S1 is merged: `contact` in the progress and `<ContactCard>` in
 * ClientProject.svelte). Flip STEP7 to true when that is done.
 */
import { expect, test, type Browser, type Page } from '@playwright/test';
import { WEB } from './stack';
import { openPeople } from './studio-helpers';

test.use({ baseURL: WEB, channel: 'chrome', viewport: { width: 375, height: 812 } });
test.describe.configure({ timeout: 90_000 });

const STEP7 = true;

interface Seed {
	lead_email: string;
	lead_user_id: string;
	client_email: string;
	project_visible: string;
	project_hidden: string;
}
let seed: Seed;

test.beforeEach(async ({ request }) => {
	const res = await request.post(`/api/test/seed`);
	expect(res.ok(), 'the test seed must succeed').toBeTruthy();
	seed = await res.json();
});

async function signInAs(page: Page, email: string) {
	const res = await page.request.post('/api/test/sign-in-as', { data: { email } });
	expect(res.status()).toBe(204);
}

async function open(page: Page, path: string) {
	await page.goto(path);
	await page.locator('html[data-hydrated]').waitFor();
}

async function leadPage(browser: Browser): Promise<Page> {
	const page = await (await browser.newContext({ baseURL: WEB, viewport: { width: 375, height: 812 } })).newPage();
	await signInAs(page, seed.lead_email);
	return page;
}

/** The People panel's "Client contact". */
async function contactSection(page: Page) {
	return (await openPeople(page)).getByTestId('contact-setting');
}
async function pickContact(page: Page, name: string) {
	await page.getByTestId('contact-setting').getByRole('button', { name: /change Client contact$/ }).click();
	await page.getByRole('dialog', { name: 'Client contact' }).getByRole('button', { name }).click();
}
/** The note's dialog, open. */
async function noteDialog(page: Page) {
	await page.getByRole('button', { name: /note to the client$/ }).click();
	const dialog = page.getByRole('dialog', { name: 'Note to the client' });
	await expect(dialog.locator('#note')).toBeEnabled();
	return dialog;
}

test('lead_sets_contact_and_client_sees_buttons', async ({ page, browser }) => {
	const lead = await leadPage(browser);
	await open(lead, `/projects/${seed.project_visible}`);
	const section = await contactSection(lead);
	await pickContact(lead, 'Lena');
	await expect(lead.getByText('Client contact saved.')).toBeVisible();
	await expect(section.getByTestId('contact-warning')).toHaveCount(0);
	// What the studio set is what the API holds.
	const view = await (await lead.request.get(`/api/projects/${seed.project_visible}/contact`)).json();
	expect(view.contact.name).toBe('Lena');
	expect(JSON.stringify(view).toLowerCase()).not.toContain('whatsapp');

	test.fixme(!STEP7, 'needs Step 7: the card on the client page');
	await signInAs(page, seed.client_email);
	await open(page, `/projects/${seed.project_visible}`);
	const card = page.getByTestId('contact-card');
	await expect(card).toContainText('Your contact: Lena');
	const email = card.getByRole('link', { name: 'Email Lena' });
	await expect(email).toHaveAttribute('href', /^mailto:lena@xperie\.nz\?subject=About%20Alpha$/);
	expect((await email.boundingBox())!.height).toBeGreaterThanOrEqual(44);
	// No horizontal scroll on a phone.
	expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
	await lead.context().close();
});

test('no_whatsapp_number_shows_email_only', async ({ page, browser }) => {
	const lead = await leadPage(browser);
	await open(lead, `/projects/${seed.project_visible}`);
	// The studio page has no WhatsApp setting for the contact.
	await expect(await contactSection(lead)).not.toContainText(/whatsapp/i);

	test.fixme(!STEP7, 'needs Step 7: the card on the client page');
	const set = await lead.request.put(`/api/projects/${seed.project_visible}/contact`, {
		data: { user_id: seed.lead_user_id }
	});
	expect(set.status()).toBe(204);
	await signInAs(page, seed.client_email);
	await open(page, `/projects/${seed.project_visible}`);
	const card = page.getByTestId('contact-card');
	await expect(card.getByRole('link')).toHaveCount(1);
	await expect(card).not.toContainText(/whatsapp/i);
	await lead.context().close();
});

test('note_checkbox_hidden_without_client_login', async ({ browser }) => {
	const lead = await leadPage(browser);
	// Alpha has a client login: the box is there, and unticked.
	await open(lead, `/projects/${seed.project_visible}`);
	const box = (await noteDialog(lead)).getByLabel('Also send to the client');
	await expect(box).toBeVisible();
	await expect(box).not.toBeChecked();
	// Beta has none: no box.
	await open(lead, `/projects/${seed.project_hidden}`);
	await expect((await noteDialog(lead)).getByLabel('Also send to the client')).toHaveCount(0);
	await lead.context().close();
});

test('note_sent_flag_toast', async ({ browser }) => {
	const lead = await leadPage(browser);
	await open(lead, `/projects/${seed.project_visible}`);
	let note = await noteDialog(lead);
	await note.locator('#note').fill('Cut 2 is up');
	await note.getByLabel('Also send to the client').check();
	await note.getByRole('button', { name: 'Save note' }).click();
	await expect(lead.getByText('Saved. It is sent to the client too.')).toBeVisible();
	// The box is unticked again the next time.
	note = await noteDialog(lead);
	await expect(note.getByLabel('Also send to the client')).not.toBeChecked();
	// A plain save says the plain thing.
	await note.locator('#note').fill('Cut 3 soon');
	await note.getByRole('button', { name: 'Save note' }).click();
	await expect(lead.getByText('Note saved.')).toBeVisible();
	await lead.context().close();
});

test('keyboard_sets_contact', async ({ browser }) => {
	const lead = await leadPage(browser);
	await open(lead, `/projects/${seed.project_visible}`);
	const pick = (await contactSection(lead)).getByRole('button', { name: /change Client contact$/ });
	await pick.focus();
	await lead.keyboard.press('Enter');
	await expect(lead.getByRole('dialog', { name: 'Client contact' })).toBeVisible();
	// The arrow keys move through the people, Enter chooses.
	await lead.keyboard.press('ArrowDown');
	await lead.keyboard.press('Enter');
	await expect(lead.getByText('Client contact saved.')).toBeVisible();
	const view = await (await lead.request.get(`/api/projects/${seed.project_visible}/contact`)).json();
	expect(view.contact).not.toBeNull();
	await lead.context().close();
});
