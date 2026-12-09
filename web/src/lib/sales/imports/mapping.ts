/** Choosing what each column of a file holds. Pure functions, so they run in Node tests. */

import type { Mapping, Target } from './types';

/** What a column can be, in the order the picker lists them (plain words). */
export const TARGETS: { value: Target; label: string }[] = [
	{ value: 'name', label: 'Name' },
	{ value: 'first_name', label: 'First name' },
	{ value: 'last_name', label: 'Last name' },
	{ value: 'job_title', label: 'Job title' },
	{ value: 'company_name', label: 'Company' },
	{ value: 'phone', label: 'Phone' },
	{ value: 'corporate_phone', label: 'Company phone' },
	{ value: 'email', label: 'Email' },
	{ value: 'linkedin_url', label: 'LinkedIn link' },
	{ value: 'website', label: 'Company website' },
	{ value: 'location', label: 'Location' },
	{ value: 'segment', label: 'Segment' },
	{ value: 'sub_segment', label: 'Sub-segment' },
	{ value: 'lead_date', label: 'Lead date' },
	{ value: 'data_source', label: 'Data source' },
	{ value: 'lead_category', label: 'Lead category' },
	{ value: 'status', label: 'Status' },
	{ value: 'follow_up_date', label: 'Follow-up date' },
	{ value: 'remarks', label: 'Remarks' },
	{ value: 'call_date', label: 'Call date' },
	{ value: 'latest_call_date', label: 'Latest call date' },
	{ value: 'meeting_date', label: 'Meeting date' },
	{ value: 'meeting_time', label: 'Meeting time' },
	{ value: 'meeting_remarks', label: 'Meeting remarks' },
	{ value: 'assignee', label: 'Assignee' },
	{ value: 'apollo_id', label: 'Apollo id' }
];

export function targetLabel(t: Target): string {
	return TARGETS.find((x) => x.value === t)?.label ?? t;
}

/** The mapping with column `index` set to `target` (`null` ignores it). */
export function setColumn(mapping: Mapping, index: number, target: Target | null): Mapping {
	return mapping.map((t, i) => (i === index ? target : t));
}

/** Targets that more than one column is set to. */
export function duplicateTargets(mapping: Mapping): Target[] {
	const seen = new Set<Target>();
	const twice = new Set<Target>();
	for (const t of mapping) {
		if (!t) continue;
		if (seen.has(t)) twice.add(t);
		seen.add(t);
	}
	return [...twice];
}

/** The error under one column: set when another column holds the same thing. */
export function columnError(mapping: Mapping, index: number): string | null {
	const t = mapping[index];
	if (!t) return null;
	return duplicateTargets(mapping).includes(t)
		? `Another column is also set as ${targetLabel(t).toLowerCase()}.`
		: null;
}

/** Why the mapping cannot start an import, in plain words. */
export function mappingErrors(mapping: Mapping): string[] {
	const out: string[] = [];
	for (const t of duplicateTargets(mapping)) {
		out.push(`More than one column is set as ${targetLabel(t).toLowerCase()}.`);
	}
	const has = (t: Target) => mapping.includes(t);
	if (!has('name') && !has('first_name')) out.push('Choose the column that holds the name.');
	if (!has('phone') && !has('corporate_phone') && !has('email') && !has('apollo_id')) {
		out.push('Choose a phone or email column.');
	}
	return out;
}

/** Start is allowed once Name and one of Phone or Email are mapped, and no two columns clash. */
export function canStart(mapping: Mapping): boolean {
	return mappingErrors(mapping).length === 0;
}
