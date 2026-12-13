/**
 * The stacked world of the UI redesign's browser tests (Task V1): `POST /api/test/ux-world` wipes
 * the database and builds every person and row the shell, walk and dialog specs read, in one
 * call (see `crates/api/src/test_support_ux_world.rs`). Sign anyone in with `signInAs(page,
 * world.people.<key>.email)`.
 */
import { expect, type APIRequestContext } from '@playwright/test';
import { API } from './stack';

export interface UxPerson {
	id: string;
	email: string;
	/** The display name, as the account button shows it. */
	name: string;
	/** The role's name, as the account button shows it ("{name}, {role}"). */
	role: string;
}

export type UxPersonKey =
	| 'admin'
	| 'admin_takes_leads'
	| 'lead_artist'
	| 'artist'
	| 'limited_artist'
	| 'freelancer'
	| 'meera'
	| 'client'
	| 'sales_lead'
	| 'rep'
	| 'rep_b';

export interface UxLead {
	id: string;
	name: string;
	phone: string;
}

export interface UxWorld {
	/** The studio's day (IST), `YYYY-MM-DD`. */
	today: string;
	people: Record<UxPersonKey, UxPerson>;
	/** One page of each kind, so a spec needs no guessing. */
	detail: {
		/** SCH-A "Lumen film": the staff Artist, Meera and the Freelancer's studio work. */
		project: string;
		/** A review room whose client sent comments (the Admin and its Lead can open it). */
		review_room: { project_id: string; version_id: string };
		/** The client's own project CH-1 "Alpha" and its review room. */
		client_project: string;
		client_review_room: { project_id: string; version_id: string };
		/** A date change on Alpha waiting for the client's answer. */
		client_date_answer: { project_id: string; change_id: string };
		/** One of rep A's leads, untouched by the counts below. */
		sales_person: string;
		/** Tidal Watches, the company of the Admin who takes leads. */
		sales_company: string;
		/** A finished import of the hot list. */
		sales_import: string;
		/** The built-in Artist role. */
		role: string;
		/** Meera, a studio person (her data page). */
		studio_person: string;
	};
	sales: {
		/** Rep A's leads called today (two). */
		called_today: UxLead[];
		/** Rep A's leads whose WhatsApp waits for a reply (two). */
		inbox_waiting: UxLead[];
		/** Parked leads (two: one of rep A's, one of rep B's). */
		parked: UxLead[];
		takes_leads_company: string;
	};
	/** Each fixture's own answer: seed, schedule, my_work, client_home, review, sales. */
	fixtures: Record<'seed' | 'schedule' | 'my_work' | 'client_home' | 'review' | 'sales', Record<string, unknown>>;
}

export async function uxWorld(request: APIRequestContext): Promise<UxWorld> {
	const res = await request.post(`${API}/api/test/ux-world`, { timeout: 180_000 });
	expect(res.status(), await res.text()).toBe(200);
	return (await res.json()) as UxWorld;
}
