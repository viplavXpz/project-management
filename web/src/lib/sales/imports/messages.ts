/** Plain sentences for the codes the imports API answers with (never show a code). */
export const IMPORT_MESSAGES: Record<string, string> = {
	unsupported_file: 'This file type is not supported. Save it as a .csv or .xlsx file.',
	file_too_large: 'This file is too large. Split it into smaller files.',
	too_many_rows: 'This file has too many rows. Split it into smaller files.',
	unreadable_file: 'We could not read this file. Save it again as a .csv or .xlsx file.',
	empty_file: 'This file has no rows.',
	apollo_not_set_up: 'Apollo is not set up yet.',
	apollo_busy: 'Apollo is busy. Try again in a few minutes.',
	apollo_key_cannot_read: 'The Apollo key cannot read saved lists. Allow it in Apollo, or import a file.',
	apollo_rejected: 'Apollo did not accept the request.',
	apollo_unavailable: 'Apollo is not answering. Try again in a few minutes.',
	already_started: 'This import has already started.',
	invalid_mapping: 'Check the columns: the name and a phone or email are needed.',
	not_finished: 'This import is still running.',
	already_undone: 'This import was already undone.',
	already_decided: 'Someone has already decided this row.',
	not_allowed: 'That choice does not fit this row.',
	cannot_save: 'This row cannot be saved as it is. Add the lead by hand, or leave the row out.',
	name_taken: 'Another list has that name.'
};
