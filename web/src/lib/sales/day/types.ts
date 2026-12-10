/** Shapes of lane B's API answers (the generated contract has them too; kept here so this
 *  folder reads on its own). */
import type { components } from '$lib/api/schema';

export type Today = components['schemas']['TodayResponse'];
export type TodaySection = components['schemas']['TodaySection'];
export type TodayItem = components['schemas']['TodayItem'] & {
	/** From the server's Today fields (R2): the newest note, the status's name, the tries so far. */
	last_note?: string | null;
	status_label?: string | null;
	tries?: number | null;
	tries_max?: number | null;
};
/** One person called today: who, what was set, and when. Provisional shape until R2's report. */
export interface DoneItem {
	person_id: string;
	name: string;
	company_name?: string | null;
	status_label: string | null;
	follow_up_on: string | null;
	follow_up_time: string | null;
	at: string;
}
export type DaySettings = components['schemas']['DaySettingsBody'];
export type RepView = components['schemas']['SalesRepView'];
export type ParkedPage = components['schemas']['ParkedPage'];
export type ParkedItem = components['schemas']['ParkedItem'];
export type CoverView = components['schemas']['SalesCoverView'];
export type TeamMember = components['schemas']['SalesTeamMember'];
