/** What the sales API answers for people and companies (lane A). Kept by hand so the pages do
 *  not wait for the generated contract; the field names are the server's. */

export type Lane = 'working' | 'meeting' | 'closed';

export interface StatusDef {
	code: string;
	label: string;
	lane: Lane;
	needs_follow_up: boolean;
	quick_button: boolean;
	hidden: boolean;
	position: number;
	/** The shown code (editable); `code` is the stable key. */
	short_code?: string;
}

export interface StatusesResponse {
	statuses: StatusDef[];
	lost_reasons: string[];
	/** What a next action can be waiting for (CRM feedback, 14 Dec). */
	waiting_for?: string[];
}

export interface PersonItem {
	id: string;
	name: string;
	job_title: string | null;
	company_id: string | null;
	company_name: string | null;
	status: string;
	lane: Lane;
	follow_up_on: string | null;
	follow_up_time: string | null;
	/** The next action and what we are waiting for (CRM feedback, 14 Dec). */
	follow_up_action?: 'call' | 'email' | 'whatsapp' | null;
	waiting_for?: string | null;
	main_phone: string | null;
	country: string | null;
	time_zone: string | null;
	tries: number;
	parked: boolean;
	last_activity_at: string | null;
	owner_id: string | null;
	owner_name: string | null;
	/** The rep who booked the meeting, once the lead went to the closer (lead and Admin only in
	 *  the list; everyone who sees the person on its page). */
	sdr_id?: string | null;
	sdr_name?: string | null;
}

export interface PersonPage {
	items: PersonItem[];
	next_cursor: string | null;
}

export interface PhoneView {
	id: string;
	e164: string;
	is_main: boolean;
	valid: boolean;
	raw: string | null;
}

export interface Colleague {
	id: string;
	name: string;
	job_title: string | null;
	status: string;
	main_phone: string | null;
	/** The status's name (the server sends it with the lead page's colleagues). */
	status_label?: string;
	/** Their rep (the lead page's company block); absent: not sent. */
	owner_name?: string | null;
}

/** The lead's newest call, for the brief's "Last call". */
export interface LastCall {
	at: string;
	/** Said answered in its wrap-up; null for a call with no wrap-up. */
	connected: boolean | null;
	/** The call's own result when it rang through us (`answered`, `no_answer`, `busy`...). */
	result: string | null;
	talk_s: number | null;
	direction: 'in' | 'out' | null;
	/** The status it left the lead in, by name. */
	outcome: string | null;
}

/** One thing sent to the lead, for the brief's "Sent". */
export interface SentItem {
	at: string;
	channel: 'email' | 'whatsapp' | string;
	/** "Email · Brochure.pdf" for an email with files (review, 17 Dec). */
	what: string;
	brochure: boolean;
	/** The template's files an email carried. */
	files?: string[];
}

/** One of the studio's projects for the company, as sales sees it. */
export interface CompanyProject {
	name: string;
	state: 'setting_up' | 'in_production' | 'delivered' | string;
	delivery_on: string | null;
}

/** The lead's company on the brief (16 Dec): Apollo's free facts, client or prospect, the work. */
export interface LeadCompany {
	id: string;
	name: string;
	client_since: string | null;
	website: string | null;
	location: string | null;
	country: string | null;
	segment: string | null;
	sub_segment: string | null;
	/** From Apollo's NAICS/SIC codes. */
	industry: string | null;
	linkedin_url: string | null;
	phone: string | null;
	founded_year: number | null;
	projects: CompanyProject[];
	project_count: number;
	also_here: AlsoHere[];
}

export interface PersonDetail extends PersonItem {
	/** Only in the answer to a status change: it closed the lead as No number found (no mobile). */
	closed_no_mobile?: boolean;
	/** The lead's own time zone (IANA), by Today's rule (22 Dec 2026). */
	zone?: string;
	/** Outside 9:00 to 19:00 in `zone`: when a call may go (Call asks first until then). Null
	 *  inside calling hours, or with calling hours switched off. */
	calls_from?: string | null;
	/** A reply waiting for an answer (audit 23 Dec): `whatsapp` or `email` (the newest), when it
	 *  came, and its first words. The lead page's banner says it; its Done clears it. */
	replied_on?: string | null;
	replied_at?: string | null;
	reply_preview?: string | null;
	/** Booked by the caller and no longer theirs: read only. */
	read_only?: boolean;
	email: string | null;
	linkedin_url: string | null;
	location: string | null;
	meeting_at: string | null;
	meeting_remarks: string | null;
	lost_reason: string | null;
	do_not_contact: boolean;
	whatsapp_opt_out: boolean;
	email_opt_out: boolean;
	email_bounced: boolean;
	lead_date: string | null;
	data_source: string | null;
	lead_category: string | null;
	list_name: string | null;
	updated_at: string;
	/** The numbers a rep may see: never a landline, toll-free or company number (the owner,
	 *  23 Dec: those are kept so the lead is found by them, but hidden). */
	phones: PhoneView[];
	/** How many such hidden numbers the lead has. Absent from an older API. */
	hidden_phones?: number;
	colleagues: Colleague[];
	counts: { calls: number };
	/** The switched-on "Brochure" email template, for "Email the brochure" (17 Dec: the brochure
	 *  is an email template with its PDF); null when there is none. */
	brochure_template_id?: string | null;
	/** From the server's lead-page fields (R2): the newest note, and the try limit for "2 of 5".
	 *  Absent from an API that does not send them yet: the page then shows nothing for them. */
	last_note?: { text: string; at: string; by: string | null } | null;
	tries_max?: number;
	status_code?: string;
	status_label?: string;
	meeting_id?: string | null;
	/** "Find numbers and emails" (Apollo): `waiting` while a number is on its way, `none` when
	 *  Apollo found none (and the lead still has no valid number). */
	apollo_number?: 'waiting' | 'none' | null;
	/** Someone who rang us, not yet a lead: taking away their last number leaves them open. */
	unknown_caller?: boolean;
	/** The lead page's brief (16 Dec). Optional: an older API sends none of them. */
	headline?: string | null;
	/** When the lead was added here. */
	added_at?: string;
	last_call?: LastCall | null;
	sent?: SentItem[];
	company?: LeadCompany | null;
	/** India or International (22 Dec), and false when the number or country does not fit it. */
	market?: 'india' | 'international';
	market_fit?: boolean;
}

export interface TimelineItem {
	id: string;
	at: string;
	actor_id: string | null;
	actor_name: string | null;
	kind: 'note' | 'status' | 'owner' | 'import' | 'meeting' | 'whatsapp' | 'email' | 'call' | 'onboarded' | 'change' | 'next_action';
	summary: string;
	data: Record<string, unknown>;
	ref_id: string | null;
	/** The caller wrote it, so they may edit it (CRM feedback, 14 Dec). */
	mine?: boolean;
	/** Edited by its author: "(edited)". */
	edited?: boolean;
	/** The caller's latest outcome, which can still be changed or deleted. */
	can_undo?: boolean;
}

export interface TimelinePage {
	items: TimelineItem[];
	next_before: string | null;
}

export interface CompanyItem {
	id: string;
	name: string;
	website: string | null;
	location: string | null;
	country: string | null;
	segment: string | null;
	sub_segment: string | null;
	/** When it became a client (its first project); null: a prospect. */
	client_since?: string | null;
	people_count: number;
	/** How many reps have people there (a company has no owner since 15 Dec). */
	rep_count?: number;
}

export interface CompanyPage {
	items: CompanyItem[];
	next_cursor: string | null;
}

/** Someone at the company who works with another rep: name, job title and their rep only. */
export interface AlsoHere {
	name: string;
	job_title?: string | null;
	rep_name?: string | null;
}

export interface CompanyDetail {
	id: string;
	name: string;
	website: string | null;
	location: string | null;
	country: string | null;
	segment: string | null;
	sub_segment: string | null;
	notes: string | null;
	client_since?: string | null;
	updated_at: string;
	/** The caller's own people there, in full. */
	people: Colleague[];
	/** The other reps' people there. */
	also_here: AlsoHere[];
}

/** The body of `POST /api/sales/people/{id}/status`. */
export interface SetStatusBody {
	code: string;
	follow_up_on?: string | null;
	follow_up_time?: string | null;
	meeting_at?: string | null;
	meeting_remarks?: string | null;
	lost_reason?: string | null;
	follow_up_action?: 'call' | 'email' | 'whatsapp';
	waiting_for?: string;
	/** A status that needs no follow-up: keep (true) or remove (false) the lead's next action. */
	keep_next_action?: boolean;
	/** The client's email, saved to the lead with the change (Mail brochure and Meeting scheduled
	 *  need one, 23 Dec). */
	email?: string;
}

/** What the wrap-up answers. */
export interface WrapUpResult {
	next_person_id: string | null;
	tries: number;
	next_try_at: string | null;
	parked: boolean;
	/** The tries ran out for the first time: the lead goes to another rep when one is free. */
	moving_on?: boolean;
	/** The follow-up after the call ("Later today" chose it), on the rep's clock. */
	follow_up_on?: string | null;
	follow_up_time?: string | null;
	/** The lead has no mobile number, so this outcome closed it as No number found. */
	closed_no_mobile?: boolean;
}
