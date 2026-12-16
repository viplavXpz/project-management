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
}

export interface ImportPreview {
	token: string;
	columns: ImportColumn[];
	rows: number;
	counts: Counts;
	problems: string[];
	suggested_list_name: string;
	file_name: string | null;
}

export interface ImportRecount {
	counts: Counts;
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

export type Decision = 'merge' | 'create' | 'skip' | 'mark_repeat';

export interface ReviewPerson {
	id: string;
	name: string;
	email: string | null;
	status: string;
	company_name: string | null;
	phone: string | null;
}

export interface IncomingRow {
	name: string | null;
	job_title: string | null;
	company_name: string | null;
	email: string | null;
	phone: string | null;
	raw_phone: string | null;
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
}

export interface ApolloListView {
	id: string;
	name: string;
	count: number;
}
