/** Plain-language sentences for the API's error codes (never show a raw code to a person). */
const MESSAGES: Record<string, string> = {
	last_admin: 'At least one Admin must remain.',
	locked_cap_for_client_role: "Clients can't be given that permission.",
	locked_cap_for_studio_role: 'That permission is only for clients.',
	unknown_capability: "That permission doesn't exist.",
	builtin_role_not_deletable: "Built-in roles can't be deleted. Make a copy to change one.",
	role_in_use: 'This role is still in use. Move people to another role first.',
	side_mismatch: 'That role belongs to the other side (studio or client).',
	role_side_mismatch: 'That role belongs to the other side (studio or client).',
	admin_role_fixed: "The Admin role's permissions can't be changed.",
	builtin_scope_fixed: "A built-in role's project access can't be changed.",
	freelancer_requires_assigned_scope:
		'Freelancers can only have a role that works on assigned projects.',
	role_not_allowed_for_freelancer:
		'Freelancers can only have a role that works on assigned projects.',
	invalid_name: 'Enter a name (up to 120 characters for projects, milestones and companies, 80 for roles), on one line.',
	invalid_display_name: "Enter the person's name.",
	invalid_identifier: 'Enter an email address, or a real WhatsApp number with the country code.',
	invalid_project_scope: "Client roles don't have a project access setting.",
	name_taken: 'A role with that name already exists.',
	already_invited: 'This person has already been invited.',
	already_exists: 'This person already has an account.',
	workspace_email_required: 'Studio team members need an email address from your company domain.',
	access_end_invalid: 'Choose an access end date that is today or later.',
	never_accepted: "This person hasn't accepted their invitation yet, so they can't be reactivated.",
	unknown_role: "That role doesn't exist.",
	role_exceeds_inviter: "You can't give someone more access than you have.",
	code_taken: 'A project with that code already exists.',
	invalid_code: 'Enter a project code of up to 40 characters, without spaces.',
	invalid_round_limit: 'Review rounds must be a number from 0 to 20.',
	invalid_send_mode: 'Choose who can send feedback.',
	unknown_company: "That client company doesn't exist.",
	unknown_template: "That template doesn't exist.",
	project_not_empty: 'Templates can only start an empty project.',
	empty_plan: 'Add at least one milestone first.',
	delivery_required: 'A plan needs exactly one final delivery milestone.',
	delivery_exists: 'This project already has a final delivery milestone.',
	dates_out_of_order: 'Client-facing dates must not go backwards: check the order and the dates.',
	no_client_lead: 'Invite a client lead who can confirm the plan before sending it.',
	dates_not_set:
		'Some client milestones still have the dates the template gave them. Set their real dates before sending the plan.',
	plan_not_confirmed: 'The client has not confirmed a plan yet, so the final delivery cannot be marked done.',
	already_confirmed: 'The client has already confirmed this plan.',
	plan_changed: 'The plan changed after it was sent. Ask the studio to send it again.',
	not_sent: 'No plan is waiting for confirmation.',
	date_locked:
		'This date is agreed with the client. Moving it, removing the milestone or making it internal needs their approval: send them a request.',
	plan_sent:
		'The plan is with the client for confirmation. Wait until they confirm it (or change the plan) before asking for or approving a change.',
	beyond_agreed_date: 'That is later than the date agreed with the client. Ask them to move it first.',
	bad_dates: 'The start date must not be after the end date.',
	task_outside_milestone: "A task's dates must sit inside its milestone's dates.",
	invalid_assignee: 'Choose active studio team members only.',
	has_tasks: "This milestone is split into tasks: it's done when its tasks are.",
	tasks_outside_milestone:
		"Some of this milestone's tasks fall outside those dates. Move or shorten the tasks first.",
	milestone_done: "This milestone is already done. Reopen it before splitting it into tasks.",
	invalid_date: 'Enter a date between the years 2000 and 2100.',
	bad_order: 'The milestone list changed. Reload and try again.',
	request_pending: 'A request for this milestone is already waiting for the client.',
	not_agreed: "This milestone doesn't have an agreed date yet.",
	same_date: "That's the date already agreed.",
	earlier_than_planned_end:
		'Plan the work to finish by that date first, then ask the client to move it earlier.',
	invalid_reason: 'Give the client a short reason (up to 500 characters).',
	invalid_note: 'Keep the note short (200 characters for the client note, 500 for other notes), on one line.',
	invalid_job_type: 'Keep the kind of job to 60 characters, on one line.',

	// Media: sharing, release, watermarks, downloads, briefs, admin jobs (Plan 3, Task 13).
	project_archived: 'This project is archived, so nothing new can be uploaded, shared or released.',
	final_not_shareable: 'Final masters are released to the client, not shared for review.',
	internal_milestone: "Versions on an internal milestone can't be shared with the client.",
	already_shared: 'This version is already shared with the client.',
	empty_version: 'Add at least one file to this version first.',
	files_not_ready:
		'Some files in this version are still processing or failed. Wait until they are all ready, or replace them.',
	not_shared: "This version isn't shared with the client.",
	not_final: 'Only final versions on the delivery milestone can be released.',
	not_delivery_milestone: 'Final masters can only be released from the final delivery milestone.',
	already_released: 'These masters have already been released to the client.',
	final_not_released: "This final hasn't been released to the client yet, so it can't be downloaded.",
	file_not_uploaded: "This file hasn't finished uploading, so there is nothing to download.",
	not_own_brief: 'You can only change or remove brief files you uploaded yourself.',
	brief_note_locked: "A brief file's note can't be changed after it is uploaded. Upload it again with the new note.",
	note_too_long: 'Keep the note to 300 characters.',
	file_in_version: "This file is part of a version, so it can't be removed.",
	invalid_job_status: 'Choose a job status from the list.',
	job_not_replayable: 'Only failed or dead jobs can be run again. This one has already been queued.',
	storage_unavailable: "File storage isn't responding right now. Please try again in a moment.",

	preview_read_only:
		"You're previewing the app as someone else, so nothing can be changed. Exit the preview to make changes (if you started it in another tab, reload this page).",
	request_stale: 'The date this asked about is no longer the agreed one. Ask the studio to send a new request.',
	planned_end_after_new_date: 'The plan now runs past the requested date, so it cannot be approved.',
	already_decided: 'This request has already been decided.',
	not_late: 'It arrived on time, so there is nothing to flag.',
	invalid_weekdays: 'Choose at least one working day.',
	invalid_hours: 'The working day must start before it ends.',
	invalid_holidays: 'Each holiday needs a date and a name.',
	is_staff: 'That address belongs to someone in the studio team, so they can’t be invited as a client.',
	belongs_to_other_company:
		'That address belongs to a person at another client company, so they can’t join this project.',
	user_deactivated: 'That person’s account is deactivated. Reactivate them in Admin → People first.',
	already_member: 'That person is already on this project. Use Change role to give them another role.',
	workspace_address:
		'That is a studio address. Studio team members are invited from Admin → People and sign in with Google.',
	has_signed_in:
		'This person has already signed in, so they can’t be deleted. Deactivate them instead.',
	last_confirmer:
		'This is the last person who can confirm the plan or decide the date change waiting for the client. Invite or promote someone else first.',
	preview_access_ended: 'This freelancer’s access has ended, so there is nothing to preview.',
	rate_limited: 'Too many requests. Please wait a moment and try again.',
	invalid_request: "Some of what you entered isn't valid. Please check it and try again."
};

const FALLBACK = "That change isn't allowed.";

/**
 * The sentence for a failed API response. `overrides` words a code for the screen it appears on
 * (`name_taken` means a role on the roles screen and a company on the clients screen).
 */
export async function errorText(
	res: Response,
	overrides: Record<string, string> = {}
): Promise<string> {
	if (res.status === 401) return 'Your session has ended. Please sign in again.';
	if (res.status === 404) return "That doesn't exist, or you no longer have access to it.";
	try {
		const body = await res.json();
		return overrides[body?.error] ?? MESSAGES[body?.error] ?? FALLBACK;
	} catch {
		return FALLBACK;
	}
}

/** Wording for the screens that create client companies. */
export const COMPANY_MESSAGES: Record<string, string> = {
	name_taken: 'A client company with that name already exists.',
	invalid_name: 'Enter a company name of up to 120 characters, on one line.'
};

/** Wording for the role editor. */
export const ROLE_MESSAGES: Record<string, string> = {
	invalid_name: 'Enter a role name of up to 80 characters.'
};
