/** Saving on the one company page: details and name through `PATCH /api/companies/{id}`, the sales
 *  part through `PATCH /api/companies/{id}/sales`. Both carry the `updated_at` the page last saw and
 *  keep it current from each answer, so edits in a row do not trip over each other. */
import { sendJson } from '$lib/api/client';

export function companyPatcher(id: string, start: () => string) {
	let stamp: string | null = null;
	const send = async (path: string, fields: Record<string, unknown>): Promise<Response> => {
		const res = await sendJson(fetch, 'PATCH', path, { updated_at: stamp ?? start(), ...fields });
		if (res.ok) {
			const d = (await res.clone().json()) as { updated_at?: string };
			if (d.updated_at) stamp = d.updated_at;
		}
		return res;
	};
	return {
		/** Name, website, location, country, LinkedIn, phone, founded year. */
		patch: (fields: Record<string, unknown>) => send(`/api/companies/${id}`, fields),
		/** Segment, sub-segment, notes. */
		patchSales: (fields: Record<string, unknown>) => send(`/api/companies/${id}/sales`, fields),
		/** The page loaded a newer copy: forget what was kept. */
		reset() {
			stamp = null;
		}
	};
}

/** Sentences for what the company routes refuse with. */
export const COMPANY_PAGE_MESSAGES: Record<string, string> = {
	stale: 'Someone changed this meanwhile. The page now shows the latest. Try again.',
	name_taken: 'Another company already has that name. Choose a different name, or merge the two.',
	invalid_name: 'Enter a company name of up to 200 characters.',
	invalid_website: 'That website does not look right. Check it, or leave it empty.',
	invalid_location: 'That place is too long. Shorten it, or leave it empty.',
	invalid_country: 'Use a two-letter country code, like IN.',
	invalid_linkedin_url: 'That LinkedIn address is too long. Check it, or leave it empty.',
	invalid_phone: 'That does not look like a phone number. Use the country code for a number outside India.',
	invalid_founded_year: 'Use the year it was founded, like 2004, or leave it empty.',
	forbidden: 'You do not have the right to change that.',
	not_found: 'This company is not there any more.'
};
