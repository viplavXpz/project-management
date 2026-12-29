/** Plain sentences for the codes the people, company and wrap-up routes refuse with. */
export const PEOPLE_MESSAGES: Record<string, string> = {
	closed_by_rule: 'This lead was closed because it has no mobile number, so it cannot be undone. Add a mobile number and it comes back.',
	// The next action (CRM feedback, 14 Dec).
	waiting_for_too_long: 'Keep what we are waiting for under 200 characters.',
	lead_closed: 'This lead is closed, so it has no next action.',
	lead_parked: 'This lead is parked. The sales manager decides what happens next.',
	duplicate: 'You already have this lead.',
	// A new person's number or email is someone else's lead (review 9.2): the server names nobody.
	with_sales_team: 'This number or email is already with the sales team. Ask the sales manager.',
	phone_not_valid: 'This does not look like a valid phone number. Check it, or press Add anyway.',
	// The owner, 23 Dec: landlines, toll-free and company numbers are of no use to sales.
	unreachable_number: 'This is a landline or customer-care number. Nobody can call it, so it is not saved. Add a mobile number.',
	not_a_mobile: 'This is a landline, toll-free or office number, which we cannot use. Add the person’s mobile number.',
	// sdr #41 (23 Dec): never read as Indian for an International lead.
	country_code_needed: 'Type the number with its country code, like +44 7911 123456. This lead is International and its country is not known.',
	stale: 'Someone changed this meanwhile. The page now shows the latest. Try again.',
	not_found: 'This is no longer yours, or it does not exist.',
	phone_exists: 'This number is already on this lead.',
	invalid_name: 'Enter a name of up to 200 characters.',
	invalid_company_name: 'Enter a company name of up to 200 characters.',
	invalid_email: 'Enter an email address like name@company.com.',
	invalid_phone: 'Enter a phone number.',
	invalid_country: 'Use a two-letter country code, like IN.',
	invalid_time_zone: 'Use a time zone name, like Asia/Kolkata.',
	too_many_phones: 'A lead can have up to 10 numbers.',
	one_company: 'Choose a company or type a new one, not both.',
	empty_note: 'Write something first.',
	invalid_note: 'That note is too long.',
	follow_up_date_required: 'Pick the next action’s day.',
	meeting_time_required: 'Pick the day and time of the meeting.',
	reason_required: 'Say why it is not going ahead.',
	status_gone: 'That status was removed. Pick another.',
	onboard_instead: 'Use Mark onboarded on the company: it makes the client and the project.',
	status_required: 'Choose a status first.',
	// Mail brochure and Meeting scheduled need the client's email (23 Dec).
	email_required: "Add the client's email first: Mail brochure and Meeting scheduled need it.",
	remark_too_long: 'That remark is too long.',
	already_wrapped_up: 'This call was already wrapped up.',
	call_required: 'This call could not be found. Call again.',
	number_required: 'This lead has no number to log the call against.',
	not_a_rep: 'Only a sales rep can receive leads.',
	too_many: 'Choose up to 500 at a time.',
	nothing_to_assign: 'Choose who or what to move first.',
	too_many_quick_buttons: 'Only six statuses can be quick buttons.',
	builtin_cannot_be_deleted: 'The built-in statuses cannot be deleted, only hidden.',
	status_in_use: 'Leads are still on that status. Move them first.',
	invalid_status: 'A status needs a code in capitals, a name, and for a new one a stage.'
};

/** The people messages, with the two duplicate refusals worded for a number being added or
 *  corrected (the same check as creating a person, review S1). */
export const PHONE_MESSAGES: Record<string, string> = {
	...PEOPLE_MESSAGES,
	duplicate: 'Another of your leads has this number. Open them instead.',
	with_sales_team: 'This number is already with the sales team. Ask the sales manager.'
};
