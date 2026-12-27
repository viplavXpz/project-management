import type { Market } from '../market';

/** What the imports API sends (lane F). Mirrors the `ImportPreview`, `ImportView` and related
 *  schemas of the API contract. */

export type Target =
	| 'lead_date'
	| 'data_source'
	| 'lead_category'
	| 'location'
	| 'segment'
	| 'sub_segment'
	| 'company_name'
	| 'name'
	| 'job_title'
	| 'phone'
	| 'corporate_phone'
	| 'email'
	| 'linkedin_url'
	| 'website'
	| 'call_date'
	| 'latest_call_date'
	| 'follow_up_date'
	| 'status'
	| 'remarks'
	| 'meeting_date'
	| 'meeting_time'
	| 'meeting_remarks'
	| 'assignee'
	| 'first_name'
	| 'last_name'
	| 'apollo_id';

/** One entry per column of the file; `null` ignores the column. */
export type Mapping = (Target | null)[];

export interface ImportColumn {
	header: string;
	sample: string[];
	target: Target | null;
}

export interface Counts {
	new: number;
	repeats: number;
	no_number: number;
	review: number;
	empty: number;
	/** Of `repeats`: rows that repeat an earlier row of the same file. */
	in_file?: number;
	/** Of `repeats`: leads the file adds nothing to. */
	nothing_new?: number;
	/** Rows decided in an earlier import, handled the same way again. */
	remembered?: number;
}

export interface ImportPreview {
	token: string;
	columns: ImportColumn[];
	rows: number;
	counts: Counts;
	/** What the import would do, in plain sentences. */
	summary?: string[];
	problems: string[];
	suggested_list_name: string;
	file_name: string | null;
	/** An Apollo list's market, from its leads' countries; null for a sheet. */
	suggested_market?: Market | null;
}

export interface ImportRecount {
	counts: Counts;
	summary?: string[];
	problems: string[];
}

export interface UndoPreview {
	removable: number;
	kept: number;
}

export interface ImportView {
	id: string;
	source: 'sheet' | 'apollo';
	state: 'running' | 'done' | 'failed' | 'undone';
	list_name: string | null;
	/** The import's list (for "See them"); older servers do not send it. */
	list_id?: string | null;
	/** The list's market, and the leads whose number or country does not fit it. */
	market?: Market | null;
	market_misfits?: number | null;
	file_name: string | null;
	total: number;
	done: number;
	created: number;
	merged: number;
	skipped_no_number: number;
	skipped_other: number;
	review: number;
	review_open: number;
	keep_without_number: boolean;
	created_at: string;
	finished_at: string | null;
	error: string | null;
	undo: UndoPreview | null;
	/** What the import did, in plain sentences (one import only). */
	summary?: string[];
}

export interface ImportPersonLine {
	id: string;
	name: string;
	company_name: string | null;
	status: string;
	/** The status's name ("New lead"); `status` is its key. */
	status_label?: string;
	phone: string | null;
	assigned: boolean;
}

export type Decision = 'merge' | 'create' | 'skip' | 'mark_repeat' | 'move_company';

export interface ReviewPerson {
	id: string;
	name: string;
	email: string | null;
	status: string;
	company_name: string | null;
	phone: string | null;
	/** The existing lead's market; merged, the lead keeps it. */
	market?: Market | null;
}

export interface IncomingRow {
	name: string | null;
	job_title: string | null;
	company_name: string | null;
	email: string | null;
	phone: string | null;
	raw_phone: string | null;
	/** An email cell that is not an email, as written. */
	raw_email?: string | null;
	corporate_phone: string | null;
	location: string | null;
	status: string | null;
	remarks: string | null;
}

export interface ReviewItem {
	n: number;
	reason: string;
	reason_words: string;
	incoming: IncomingRow;
	matches: ReviewPerson[];
	choices: Decision[];
}

export interface ListView {
	id: string;
	name: string;
	priority: number;
	source: string;
	people: number;
	unassigned: number;
	called: number;
	meetings: number;
	created_at: string;
	market?: Market | null;
	/** Leads of the list that are in the other market. */
	other_market?: number;
	/** Leads the top-up can still hand out (the pool's own conditions). */
	fresh_left?: number;
	/** Where the page shows it: in the calling order, used up or archived. */
	section?: 'order' | 'used_up' | 'archived';
	archived_at?: string | null;
}

export interface ApolloListView {
	id: string;
	name: string;
	count: number;
}
