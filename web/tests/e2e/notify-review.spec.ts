/**
 * Plan 7 S1: the notification engine end to end, from a real share or round to the messages
 * the fake senders captured. No notifier service runs in the browser stack: the tests drain the
 * engine through `POST /api/test/notify/drain` and read `GET /api/test/notify/sent`.
 */
import { expect, test, type APIRequestContext } from '@playwright/test';
import { API, WEB } from './stack';
import { reviewFixture, seed, signInAs, wakingHours } from './review-helpers';

test.use({ baseURL: WEB });

interface SentEmail {
	to: string;
	subject: string;
	text: string;
	from: string | null;
	reply_to: string | null;
	headers: [string, string][];
}
interface SentWhatsApp {
	to: string;
	template: string;
	language: string;
	body: string[];
	url_suffix: string | null;
}
interface Sent {
	emails: SentEmail[];
	whatsapp: SentWhatsApp[];
}

async function drain(request: APIRequestContext) {
	const res = await request.post(`${API}/api/test/notify/drain`, { data: { now: wakingHours() } });
	expect(res.ok(), `drain: ${await res.text()}`).toBeTruthy();
	return res.json();
}

async function sent(request: APIRequestContext, to: string): Promise<Sent> {
	const res = await request.get(`${API}/api/test/notify/sent?to=${encodeURIComponent(to)}`);
	expect(res.ok()).toBeTruthy();
	return res.json();
}

/** A phone no earlier test used (the fake senders keep messages across tests). */
function freshPhone() {
	return `+9198${String(Math.floor(Math.random() * 1e8)).padStart(8, '0')}`;
}

test('client_gets_review_ready_on_both_channels', async ({ page, request }) => {
	await seed(request);
	const f = await reviewFixture(request, { state: 'shared' });
	const client = f.client_lead!;
	const phone = freshPhone();
	// The client saw the first-sign-in WhatsApp notice and has a phone.
	const informed = await request.post(`${API}/api/test/notify/informed`, {
		data: { email: client.email, phone }
	});
	expect(informed.ok()).toBeTruthy();

	await drain(request);

	const wa = (await sent(request, phone)).whatsapp;
	expect(wa).toHaveLength(1);
	expect(wa[0].template).toBe('xp_review_ready');
	expect(wa[0].language).toBe('en');
	await signInAs(page, client.email);
	const me = await (await page.request.get('/api/me')).json();
	const firstName = String(me.display_name).split(/\s+/)[0];
	expect(wa[0].body[0]).toBe(firstName);
	expect(wa[0].body[2]).toMatch(new RegExp(`, Version ${f.client_number}$`));
	// The button opens the notice: /n/{id}.
	const notice = wa[0].url_suffix!;
	expect(notice).toMatch(/^[0-9a-f-]{36}$/);

	const emails = (await sent(request, client.email)).emails;
	expect(emails).toHaveLength(1);
	expect(emails[0].subject).toMatch(new RegExp(`, Version ${f.client_number} is ready for you$`));
	expect(emails[0].text).toContain(`/n/${notice}`);
	const unsubscribe = emails[0].headers.find(([k]) => k === 'List-Unsubscribe');
	expect(unsubscribe?.[1]).toContain('c=reviews');

	// Draining again sends nothing more.
	await drain(request);
	expect((await sent(request, phone)).whatsapp).toHaveLength(1);
	expect((await sent(request, client.email)).emails).toHaveLength(1);
});

test('studio_gets_one_message_per_round', async ({ request }) => {
	await seed(request);
	// The client sent round 1 with several changes.
	const f = await reviewFixture(request, { state: 'sent' });
	await drain(request);
	const lead = (await sent(request, f.lead.email)).emails.filter((m) => /round 1 arrived on/.test(m.subject));
	expect(lead).toHaveLength(1);
	expect(lead[0].text).toMatch(/changes? from /);
	// The client hears nothing about their own round.
	const client = (await sent(request, f.client_lead!.email)).emails.filter((m) => /arrived/.test(m.subject));
	expect(client).toHaveLength(0);
});
