/** Plain-language sentences for the API's error codes (never show a raw code to a person). */
export const MESSAGES: Record<string, string> = {
	last_admin: 'At least one Admin must remain.',
	locked_cap_for_client_role: "Clients can't be given that permission.",
	locked_cap_for_studio_role: 'That permission is only for clients.',
	unknown_capability: "That permission doesn't exist.",
	builtin_role_not_deletable: "Built-in roles can't be deleted. Make a copy to change one.",
	role_in_use: 'This role is still in use. Move people to another role first.',
	side_mismatch: 'That role belongs to the other side (studio or client).',
	role_side_mismatch: 'That role belongs to the other side (studio or client).',
	admin_role_fixed: "The Admin role's name and permissions can't be changed.",
	builtin_scope_fixed: "A built-in role's project access can't be changed.",
	freelancer_requires_assigned_scope:
		'Freelancers can only have a role that works on assigned projects.',
	role_not_allowed_for_freelancer: 'A freelancer cannot have a sales role. Freelancers only see the projects they are on.',
	move_leads_first: 'Move their leads first, on the Team board (under Sales team in the menu).',
	not_a_freelancer: 'This person is not a freelancer, so there is nothing to change. Reload the page.',
	already_a_freelancer: 'This person is already a freelancer. Reload the page.',
	email_required: 'Add an email for this person first. Staff sign in with Google.',
	own_role: "You can't change your own account this way. Ask another Admin to do it.",
	own_role_to_sales: "You can't change your own role to a sales role. Ask another Admin to do it.",
	sales_role_fixed: "Sales roles can't be changed here. Choose one when you give someone a role.",
	role_area_mismatch: "A sales role can't be copied or used as a studio role.",
	invalid_name: 'Enter a name (up to 120 characters for projects, milestones and companies, 80 for roles), on one line.',
	invalid_display_name: "Enter the person's name.",
	invalid_identifier: 'Enter a real email address, like name@company.com.',
	invalid_phone: 'Enter a real WhatsApp number with the country code, or leave it empty.',
	invalid_project_scope: "Client roles don't have a project access setting.",
	name_taken: 'A role with that name already exists.',
	already_invited: 'This person has already been invited.',
	already_exists: 'This person already has an account.',
	workspace_email_required: 'Studio team members need an email address from your company domain.',
	access_end_invalid: 'Choose an access end date that is today or later.',
	never_accepted: "This person hasn't accepted their invitation yet, so they can't be reactivated.",
	unknown_role: "That role doesn't exist.",
	change_role_and_status_separately:
		'Change your own role and deactivate your account in two separate steps.',
	role_exceeds_inviter: "You can't give someone more access than you have.",
	role_exceeds_actor:
		"You can't manage someone whose role has more access than yours, or give anyone a role with more access than yours.",
	preview_target_stronger: "You can only preview someone whose access is within your own.",
	code_taken: 'A project with that code already exists.',
	invalid_code: 'Enter a project code of up to 40 characters, without spaces.',
	invalid_round_limit: 'Review rounds must be a number from 0 to 20.',
	invalid_send_mode: 'Choose who can send feedback.',
	unknown_company: "That client company doesn't exist.",
	company_fixed: 'The client company can’t change any more: something was already sent to them, or someone was invited.',
	company_needed: 'Choose a client company, or type the name of a new one.',
	invalid_length: 'A milestone takes 1 to 250 working days.',
	text_required: 'Write your question first.',
	text_too_long: 'Keep it to 500 characters.',
	too_many_questions: 'You have asked three times about this plan. Please email the studio.',
	row_incomplete: 'A new milestone needs a name, a kind, a start and an end.',
	unknown_template: "That template doesn't exist.",
	project_not_empty: 'Templates can only start an empty project.',
	empty_plan: 'Add at least one milestone first.',
	delivery_required: 'A plan needs exactly one final delivery milestone.',
	delivery_exists: 'This project already has a final delivery milestone.',
	dates_out_of_order: 'Client-facing dates must not go backwards: check the order and the dates.',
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
	bad_order: 'The milestone list changed meanwhile. It now shows the latest list: try again.',
	request_pending: 'A request for this milestone is already waiting for the client.',
	plan_sent_lead_only: 'Ask the project\u2019s Lead: this changes the plan the client has, so only the Lead can save it.',
	strands_request:
		'A date change is waiting for the client, and this would leave it impossible to approve. Withdraw that request first, or choose other dates.',
	not_agreed: "This milestone doesn't have an agreed date yet.",
	same_date: "That's the date already agreed.",
	earlier_than_planned_end:
		'Plan the work to finish by that date first, then ask the client to move it earlier.',
	invalid_reason: 'Give the client a short reason (up to 500 characters).',
	invalid_note: 'Keep the note short (200 characters for the client note, 500 for other notes), on one line.',
	invalid_job_type: 'Keep the kind of project to 60 characters, on one line.',

	// Media: sharing, release, watermarks, downloads, briefs, admin jobs (Plan 3, Task 13).
	final_not_shareable: 'Final files are delivered to the client, not shared for review.',
	internal_milestone: "Versions on an internal milestone can't be shared with the client.",
	already_shared: 'This version is already shared with the client.',
	empty_version: 'Add at least one file to this version first.',
	upload_unfinished: 'A file is still on its way to this draft. Share it once every file has arrived.',
	files_not_ready:
		'Some files in this version are still processing or failed. Wait until they are all ready, or replace them.',
	not_shared: "This version isn't shared with the client.",
	not_final: 'Only final versions on the delivery milestone can be released.',
	already_released: 'These files were delivered already.',
	final_not_released: "This final hasn't been released to the client yet, so it can't be downloaded.",
	not_own_brief: 'You can only change or remove brief files you uploaded yourself.',
	brief_note_locked: "A brief file's note can't be changed after it is uploaded. Upload it again with the new note.",
	file_in_version: "This file is part of a version, so it can't be removed.",
	invalid_job_status: 'Choose a status from the list.',
	job_not_replayable: 'Only failed or dead jobs can be run again. This one has already been queued.',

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
	user_deactivated: 'That person’s account is deactivated. Reactivate them in Settings > Staff first.',
	already_member: 'That person is already on this project. Use Change role to give them another role.',
	workspace_address:
		'That is a studio address. Studio staff are invited from Settings > Staff and sign in with Google.',
	has_signed_in:
		'This person has already signed in, so they can’t be deleted. Deactivate them instead.',
	preview_role_studio_only:
		'Only a studio role can be previewed. To see the client view, preview a person at the client.',
	preview_access_ended: 'This freelancer’s access has ended, so there is nothing to preview.',
	preview_needs_all_projects:
		'Previewing shows every project the person can see, so it needs a role that reaches all projects.',
	has_versions:
		'This milestone already has versions, so it is kept for the record and cannot be removed.',
	rate_limited: 'Too many requests. Please wait a moment and try again.',
	invalid_request: "Some of what you entered isn't valid. Please check it and try again.",

	// Uploads, versions and slots (Plan 3).
	storage_unavailable: "The file store can't be reached right now. Please try again in a moment.",
	project_archived: 'This project is archived, so nothing can be uploaded, shared or changed.',
	empty_file: 'That file is empty.',
	file_too_large: 'This file is over 2 GB. Upload a 1080p preview, or add it as a final file.',
	unsupported_type:
		'That kind of file isn’t supported here. Review and final files can be MP4, MOV, JPG, PNG, TIFF, EXR, PSD or GLB; briefs can also be PDF, Office, ZIP, CAD and Adobe files.',
	purpose_not_allowed: 'You can only upload brief files here.',
	note_only_for_briefs: 'Only brief files can have a note.',
	note_too_long: 'Keep the note short (300 characters for a brief, 500 for a version).',
	bad_filename: 'The file name is too long or contains characters that can’t be used. Rename the file and try again.',
	too_many_uploads:
		'You have 50 unfinished uploads. Finish or cancel some of them before starting another.',
	upload_not_active: 'This upload has already finished or been cancelled. Start it again.',
	upload_expired: 'This upload was left unfinished for more than 7 days, so it has expired. Start it again.',
	upload_completing: 'This upload is being finished right now, so it can’t be cancelled.',
	bad_part_numbers: 'The upload asked for the wrong parts of the file. Reload the page and resume it.',
	parts_missing: 'Some parts of the file never arrived, so the upload was cancelled. Please upload the file again.',
	size_mismatch:
		'The file that arrived is not the size that was announced, so the upload was cancelled. Please upload the file again.',
	file_purpose_mismatch:
		'That file was uploaded for a different use (review, final files or brief), so it can’t go here.',
	not_your_job:
		'Freelancers, and anyone on this project only for one check or comment, upload only to milestones given to them. Ask the Lead Artist to give you this milestone first.',
	freelancer_brief:
		'Brief files go straight to the client, so they come from the project’s own team, not a freelancer or someone on this project only for one check or comment. Send the file to the project’s Lead.',
	version_frozen:
		'This version has been shown to the client, so its files can’t change any more. Make a new version instead.',
	slot_not_found: 'That item doesn’t belong to this milestone. Reload the page and try again.',
	bad_slot_name: 'Enter an item name of up to 80 characters, on one line.',
	slot_name_taken: 'This milestone already has an item with that name.',
	duplicate_slot: 'Each item can appear only once in a version.',
	file_not_found: 'That file doesn’t exist on this project any more.',
	file_not_uploaded: 'That file never finished uploading. Upload it again.',
	carry_source_missing: 'The earlier version has no file for that item to carry over.',
	not_delivery_milestone: 'Final files can only go on the final delivery milestone.',
	label_too_long: 'Keep the version label to 80 characters.',
	invalid_label: 'Keep the version label on one line.',
	version_shared: 'This version has been shown to the client, so it is kept for the record. You can unshare it instead.',
	exr_view_not_applicable: 'Only EXR images have a colour view to choose.',
	bad_exr_view: 'Choose the standard or the ACES colour view.',
	not_processable: 'This kind of file isn’t processed, so there is nothing to redo.',
	unsupported_frame_rate:
		'This video’s frame rate is outside what the player supports (up to 120 frames per second). Export it at a standard frame rate and upload it again.',
	// Plan 3 gate fixes (backend).
	slot_in_use:
		'This item is still used by a version, or by one the client has seen, so it can’t be removed. Take it out of the version first.',
	file_not_attachable:
		'That file can’t be added: it hasn’t finished uploading, or it couldn’t be prepared. Upload it again.',
	file_processing: 'This file is already being prepared. Wait until that finishes, then try again.',
	brief_quota:
		'This project’s brief files have reached 20 GiB (about 21.5 GB) in total. Remove an old brief file to make room.',
	brief_too_large:
		'A brief file can be at most 2 GiB (about 2.1 GB). Send a smaller file, or compress it.',
	upload_in_progress: 'This file is still uploading. Cancel the upload instead.',

	// Client decisions recorded by the studio, withdrawing finals (Plan 3B).
	bad_channel: 'Choose how the client agreed: a call, a meeting, email, WhatsApp or other.',
	agreement_note_required: 'Add a short note saying how and when the client agreed.',
	agreement_note_too_long: 'Keep the note to 300 characters.',
	agreement_bad_characters: 'The note can only contain text and line breaks. Remove tabs or other special characters.',
	agreed_in_future: "The date they agreed can't be later than today.",
	agreed_before_project: "The date they agreed can't be more than a year before the project was created.",
	not_released: "This final isn't released to the client, so there is nothing to withdraw.",
	withdraw_reason_required: 'Tell the client why these files are being taken back.',
	withdraw_reason_too_long: 'Keep the reason to 300 characters.'
};

/** Sentences for information the API returns with a successful change (never a refusal). */
export const NOTICE_TEXT: Record<string, string> = {
	no_client_confirmer:
		'Nobody at the client can confirm in the portal. Record their confirmation here when they agree.'
};

/** The same notices for someone who cannot record the client's decision: "here" would send them nowhere. */
export const NOTICE_TEXT_PLAIN: Record<string, string> = {
	no_client_confirmer:
		'Nobody at the client can confirm in the portal. A studio lead can record their confirmation when they agree.'
};

/** The sentence for an error code (or the general one), for checks made before anything is sent. */
export function codeText(code: string): string {
	return MESSAGES[code] ?? FALLBACK;
}

/**
 * Plain sentences for files the server could not prepare (the processing job's permanent
 * failures, `failure_code` on a studio file). Studio only: clients never see failures.
 */
export const FILE_FAILURE_TEXT: Record<string, string> = {
	corrupt: 'The file was damaged on the way (its check did not match). Please upload it again.',
	type_mismatch: 'The file’s contents do not match its name (for example a renamed file). Check the file and upload it again.',
	unsupported_codec: 'This video uses a codec that can’t be played back here. Export it as H.264 or ProRes and upload it again.',
	unsupported_frame_rate:
		'This video’s frame rate is outside what the player supports (up to 120 frames per second). Export it at a standard frame rate and upload it again.',
	psd_no_composite: 'This PSD has no flattened preview. Save it with Maximize Compatibility and upload it again.',
	model_invalid: 'This 3D model has errors. Check it in a glTF validator and upload it again.',
	size_mismatch: 'The file that arrived is not the size that was announced. Please upload it again.',
	processing_timeout: 'Preparing this file took too long and was stopped. Re-process it, or upload a smaller file.'
};

/** For a failure without a sentence of its own. */
export const FILE_FAILED_FALLBACK = 'This file could not be prepared. Upload it again, or ask an Admin to check it.';

const FALLBACK = "That change isn't allowed.";
const GENERIC_5XX = 'Something went wrong on our side and nothing was changed. Please try again in a moment.';

/** The sentence for a lost session; `FormMessage` adds a sign-in link that comes back here. */
export const SESSION_ENDED = 'Your session has ended. Please sign in again.';

/**
 * The sentence for a failed API response. `overrides` words a code for the screen it appears on
 * (`name_taken` means a role on the roles screen and a company on the clients screen).
 */
export async function errorText(
	res: Response,
	overrides: Record<string, string> = {}
): Promise<string> {
	if (res.status === 401) return SESSION_ENDED;
	if (res.status === 404)
		return overrides.not_found ?? "That doesn't exist, or you no longer have access to it.";
	// A server-side failure is not a refusal: say so, so nobody reads it as a permission problem.
	if (res.status >= 500) {
		// A cut-off helper run says which lines were done: never the general sentence.
		try {
			const body = await res.clone().json();
			if (body?.error === 'apply_interrupted' && typeof body.message === 'string' && body.message) return body.message;
			// A screen that words this outage itself (Book meeting's "Google Calendar did not answer").
			if (typeof body?.error === 'string' && overrides[body.error]) return overrides[body.error];
		} catch {
			/* not JSON: the general sentence */
		}
		return GENERIC_5XX;
	}
	try {
		const body = await res.json();
		const code = rateLimitKey(body);
		return overrides[code] ?? overrides[body?.error] ?? MESSAGES[code] ?? MESSAGES[body?.error] ?? FALLBACK;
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

// ---------------------------------------------------------------------------------------------
// Plan 3 gate fixes, web side (P-12, QA3-12): more failure codes in plain words, and the flags a
// prepared file can carry, as sentences (never a raw code). The API codes the backend adds in
// this round (`slot_in_use`, `file_processing`, `file_not_attachable`) get their sentences in the
// backend's own block.
// ---------------------------------------------------------------------------------------------

Object.assign(FILE_FAILURE_TEXT, {
	// QA3-12: a random or damaged file named .mov lands here too, not only a renamed one.
	type_mismatch:
		'This file is a different kind of file than its name says (for example a renamed MKV, WebM or AVI). Export it in the right format, or fix its name, and upload it again.',
	// MEDIA-2: a file that stops short, and a file with nothing to show.
	incomplete_file:
		'This file is incomplete: it seems to have been cut off before the end (for example a copy that did not finish). Copy it again and upload it again.',
	no_video_track: 'This file has sound but no picture. Upload the video file instead.',
	// MEDIA-5: system trouble says so (the file is fine), instead of a generic failure.
	storage_unavailable:
		'This was a problem on our side, not with your file: the file store or the server could not be reached while it was being prepared. Re-process it in a few minutes, and ask an Admin to look if it fails again.',
	source_missing:
		'The uploaded original could not be found in the file store. Upload the file again, or ask an Admin to check storage.',
	scratch_io: 'This was a problem on our side, not with your file: the file store or the server could not be reached while it was being prepared. Re-process it in a few minutes, and ask an Admin to look if it fails again.',
	tool_unavailable: 'This was a problem on our side, not with your file: the file store or the server could not be reached while it was being prepared. Re-process it in a few minutes, and ask an Admin to look if it fails again.',
	tool_resources: 'This was a problem on our side, not with your file: the file store or the server could not be reached while it was being prepared. Re-process it in a few minutes, and ask an Admin to look if it fails again.',
	scratch_full: 'This was a problem on our side, not with your file: the file store or the server could not be reached while it was being prepared. Re-process it in a few minutes, and ask an Admin to look if it fails again.',
	file_missing: 'The uploaded file is missing from storage. Please upload it again.',
	upload_failed: 'The upload did not finish. Please upload the file again.',
	too_large_for_scratch:
		'This file is too large for the server to prepare. Make it smaller (shorter, or a lower resolution) and upload it again.',
	tool_failed: 'Preparing this file failed. Re-process it, or ask an Admin to check it.'
} satisfies Record<string, string>);

/** What each flag on a prepared file means (studio only; shown under the file). */
export const FILE_FLAG_TEXT: Record<string, string> = {
	vfr_source:
		'The source has a variable frame rate. The preview plays at a constant rate, so frame numbers may differ slightly from the source.',
	approximate_colour: 'The source’s colour information was incomplete, so the preview’s colours are approximate.',
	thumbnail_failed: 'No thumbnail could be made for this file. The file itself is fine.',
	reprocess_failed: 'The last re-process failed. The earlier preview is still shown.',
	decode_errors:
		'Parts of this file could not be read, so the preview may show gaps or glitches. Check the original and upload it again if it should be clean.',
	source_incomplete:
		'This file has fewer frames than it says it should: it seems to be cut off. Check the original and upload it again.',
	poster_failed:
		'The 3D preview picture could not be made. The model itself is fine and can be turned in the viewer; Re-process it to try again.',
	size_rounded:
		'Video needs even sizes, so the preview is one pixel smaller than the original on the odd side. The original is unchanged.',
	assumed_acescg:
		'This file has no colour space, so it is read as ACEScg. If the colours look wrong, export it again with its colour space set and upload the new file.'
};

/** The sentences for a file's flags (an unknown flag gets a general sentence, never its code). */
export function flagSentences(flags: readonly string[]): string[] {
	const out: string[] = [];
	for (const f of flags) {
		const text = FILE_FLAG_TEXT[f] ?? WORKER_FLAG_TEXT[f] ?? 'There is a note on how this file was prepared. Ask an Admin for details.';
		if (!out.includes(text)) out.push(text);
	}
	return out;
}

/** What "can't be read here" means for each kind of file (MEDIA-2: a still is not a video). */
const UNREADABLE_BY_KIND: Record<string, string> = {
	image:
		'This image can’t be read here. Export it as JPEG, PNG, TIFF, EXR or PSD and upload it again.',
	model: 'This 3D model can’t be read here. Export it as a .glb file and upload it again.',
	document: 'This file can’t be read here. Check it and upload it again.'
};

/**
 * The plain sentence for a file's failure code. `mediaKind` words the codes that name the kind
 * of file (an image that can't be read is not "a video with an unsupported codec").
 */
export function failureSentence(
	code: string | null | undefined,
	mediaKind?: string | null
): string {
	if (code === 'unsupported_codec' && mediaKind && UNREADABLE_BY_KIND[mediaKind])
		return UNREADABLE_BY_KIND[mediaKind];
	return FILE_FAILURE_TEXT[code ?? ''] ?? FILE_FAILED_FALLBACK;
}
// ---- Plan 3 gate fixes, worker side (failure codes and flags the media worker sets) ----
Object.assign(FILE_FAILURE_TEXT, {
	too_large_for_scratch:
		'This file needs more working space than this server has to prepare it. Upload a shorter or smaller 1080p preview of it, or add the full file as a final file.',
	model_too_large:
		'This 3D model is too large to prepare: over 1 GB, or too many polygons (more than 6 million triangles). Reduce it (fewer polygons, smaller textures) and upload it again.',
	image_too_large:
		'This image has too many pixels for this server to prepare. EXR and PSD files must be under 45 megapixels, for example 7680 x 4320; JPG, PNG and TIFF files up to 1,000 megapixels. Save a smaller copy and upload it again.',
	tool_failed: 'Preparing this file failed twice in the same way. Check the file, or ask an Admin to look at the job.',
	tool_crashed: 'Preparing this file failed twice in the same way. Check the file, or ask an Admin to look at the job.',
	proxy_frame_mismatch: 'The video could not be converted consistently. Export it again (constant frame rate) and upload it.',
	proxy_invalid: 'The video could not be converted consistently. Export it again (constant frame rate) and upload it.'
});

/** Studio-only file flags the worker sets (shown next to a ready file). */
export const WORKER_FLAG_TEXT: Record<string, string> = {
	reprocess_failed:
		'Re-processing this file failed, so it still shows the previous preview. Try again, or ask an Admin to check the job.'
};
// ---- Plan 3B gate fixes (backend): new refusal codes ----
Object.assign(MESSAGES, {
	agreed_too_long_ago:
		"The date they agreed can't be more than a year before the project was created.",
	withdraw_bad_characters:
		'The reason can only contain text and line breaks. Remove tabs or other special characters.',
	already_recorded: 'A decision is already recorded for this. Reload the page to see it.'
});
// ---- Plan 4 review (Foundation F4): every new refusal code, written once for all slices ----
Object.assign(MESSAGES, {
	// Comments and anchors
	empty_comment: 'Write what should change before saving.',
	comment_too_long: 'Keep a comment under 4,000 characters. Split it into two if you need more.',
	bad_characters:
		'The text can only contain words and line breaks. Remove tabs or other special characters.',
	too_many_comments: 'This version already has 500 draft comments. Send or delete some first.',
	bad_anchor: "That mark isn't inside the picture. Place it again.",
	frame_required: 'Pause on a frame before marking the video.',
	frame_out_of_range: "That frame isn't part of this video. Pause on a frame and mark it again.",
	bad_range: 'The in and out points must surround the frame you marked, inside the video.',
	pin_needs_model: 'Pins go on 3D models. On a video or a still, place a point or a rectangle.',
	mark_needs_media: 'On a 3D model, place a pin instead of a point or a rectangle.',
	unknown_rendition: 'The model changed while you were pinning. Reload the page and pin again.',
	bad_pin: "That pin couldn't be placed. Reset the view and pin again.",
	not_current_review:
		'This is an earlier version. Comments go on the latest version shared for review.',
	review_approved: 'This review is approved, so it takes no more comments.',
	not_draft: 'This comment has been sent, so it can no longer be changed.',
	not_author: 'Only the person who wrote this comment can change it.',
	not_addressed: 'Only a change the studio marked as made can be checked or reopened.',
	bad_transition: "This comment can't move to that status from where it is now. Reload the page.",
	note_required: 'Add a short reason.',
	note_too_long: 'Keep the note short: 500 characters at most (300 for a brief).',
	// The studio's board
	not_on_project: 'Only people working on this project can be assigned.',
	extra_round_pending:
		'This is an extra round waiting for a Lead Artist to accept it. Work starts once it is accepted.',
	comment_closed: 'This comment is closed, so it takes no assignee.',
	comment_not_sent: 'This feedback is not recorded yet. Record the round first, then assign it.',
	reason_required: 'Say why this is not changing: the client reads it.',
	reason_too_long: 'Keep the reason to 600 characters.',
	not_same_review: 'Only two comments of the same review can be flagged as conflicting.',
	already_flagged: 'These two comments are already flagged as conflicting.',
	same_comment: 'Choose two different comments.',
	comment_not_open: 'Only open comments from an earlier version can be marked as addressed.',
	other_milestone: 'That comment belongs to another milestone.',
	// Rounds, approvals and extra rounds
	nothing_to_send: 'There is nothing to send yet. Add a comment, check a change or approve an item.',
	cannot_send: 'Your client lead sends the feedback for your team.',
	extra_round_needs_lead:
		'The included review rounds are used up, and your role cannot ask for an extra round. Your client lead can send this feedback.',
	cannot_approve:
		'Your client lead approves, or tells the studio, who records it for you.',
	item_not_in_version: "That item isn't part of this version. Reload the page.",
	pending_comments: 'Send or delete your draft comments first.',
	send_comments_first: 'Send your comments first, or approve after the studio answers.',
	already_not_counted: 'This round is already marked as not counted.',
	batch_changed: 'Your team changed the drafts. Check the list again before sending.',
	// UX review 12.2: someone who may not approve sends only their own comments.
	not_your_comments: 'You can send only the comments you wrote. Your client lead sends the rest.',
	// Review status, sharing and release
	client_reviewing:
		'The client has started reviewing this version, so it can no longer be taken back.',
	review_status_automatic:
		'This milestone follows the review: it starts when a version is shared and is done when the client approves. If they approved outside the portal, record their approval.',
	review_not_complete: 'Only a completed review can be reopened.',
	not_approved:
		'The client has not approved the final review yet. If they approved outside the portal, record their approval first.',
	no_final_review:
		"Nothing has been shared for review yet. Share the final version, then get or record the client's approval before releasing.",
	// Feedback logged by the studio (Plan 3B)
	not_logged: 'This feedback has already been recorded, so it can no longer be changed.',
	nothing_to_record:
		'There is nothing to record yet. Log what the client said, or tick a change they checked or an item they approved.',
	logged_feedback_pending: 'Record or discard the logged feedback first.',
	// Never expected: the server refused a decision without its record (a bug, not a person's
	// mistake).
	client_decision_unrecorded: 'Something went wrong on our side. Please try again.',
	comment_not_recorded: 'Something went wrong on our side. Please try again.'
});
// Plan 5: schedule and My work
Object.assign(MESSAGES, {
	bad_window: 'Choose a first day that is on or before the last day.',
	window_too_large: 'Too much to show at once: choose at most 400 days.',
	schedule_too_large: 'Too much to show at once: choose fewer weeks.',
	done_read_only: 'Finished work cannot be moved from the schedule. Change it on the project page.',
	not_an_assignee: 'That person is no longer on this milestone. The schedule is refreshed.',
	nothing_to_change: 'Nothing changed: the dates and the person are the same.',
	schedule_changed: 'Someone else just changed this. The schedule is refreshed; try again.',
	status_not_here:
		'Review and delivery work is not finished from My work: a review is done when the client approves, and a delivery when the files are released.'
});
// Plan 5 fix round: schedule refusals with their own words (gates C-2, C-4)
Object.assign(MESSAGES, {
	needs_milestone_edit:
		'This would stretch its milestone, and you cannot change milestones on this project. Keep it inside the milestone, or ask a Lead Artist.',
	already_assigned: 'That person is already on this milestone.',
	assign_its_tasks: 'This milestone is split into tasks: give each task to someone instead.'
});
// Plan 7: notifications
Object.assign(MESSAGES, {
	last_channel: 'At least one way of reaching you has to stay on for this. Turn another one on first.',
	unknown_category: 'That kind of notification is not one you can change.',
	channel_not_offered: 'That way of sending is not available for this notification.',
	no_phone: 'WhatsApp needs a phone number on your account. Ask the studio to add yours.',
	invalid_time_zone: 'That time zone is not one we know. Choose one from the list.',
	too_many_tests: 'You have sent three test messages in the last hour. Try again a little later.'
});
// Plan 8: personal data and project media
Object.assign(MESSAGES, {
	cannot_erase_self: "You can't erase your own data. Ask another Admin.",
	confirm_mismatch: "That doesn't match. Type it exactly as shown.",
	not_on_their_projects: 'Only notes on their own projects can be removed with their data.',
	already_erased: "This person's data has already been erased.",
	invalid_reason: 'Say why, in up to 300 characters.',
	reason_has_personal_data: "Leave their name and contact details out of the reason: it is kept after they're erased.",
	person_erased: "This person's data was erased, so they can't be reactivated. Invite them again if they come back.",
	project_not_archived: 'Archive the project first. Media can only be deleted from archived projects.',
	nothing_to_restore: 'There is no deleted media to restore.',
	too_late_to_restore:
		'Too late to restore here: the files are already being removed from storage. For 30 more days they can still be recovered from the storage safety copy (see docs/operations/personal-data.md).',
	// H3: decision-history export
	history_too_large:
		'This project has more than 5,000 history entries, too many for one export. Ask an Admin to export it from the database.',
	unsupported_format: 'Choose CSV or PDF.',
	// H2: the audit viewer
	bad_audit_range: 'Choose a start day that is on or before the end day, and a range of at most one year.',
	invalid_filter: 'One of the filters is not valid. Clear the filters and try again.'
});
/** Too many wrong sign-in codes from this browser (gate P-2, P-6): for how long, and the three
 *  ways out (an Admin's "Clear sign-in lock" is the third). */
export const TOO_MANY_CODES_TEXT =
	'Too many wrong codes have been entered for this account, so sign-in from this browser is paused for the next day. Try again tomorrow, sign in from a device you have used before, or ask the studio to clear it.';
/** The slowdown after many wrong codes across browsers (SEC-1): `429 rate_limited`, `limit`
 *  `signin`, with how long to wait. */
export function signInWaitText(retryAfterSeconds: number): string {
	const s = Math.max(1, Math.ceil(retryAfterSeconds));
	const wait = s < 60 ? `${s} second${s === 1 ? '' : 's'}` : `${Math.ceil(s / 60)} minute${Math.ceil(s / 60) === 1 ? '' : 's'}`;
	return `Several wrong codes have been entered for this account. Wait ${wait}, then enter your code again.`;
}
/** The record limit (gate P-6); screens add the link to the correction document (P-1). */
export const RECORD_LIMIT_TEXT =
	"You've recorded 30 client decisions in the last hour, the most allowed. Spread a catch-up over a few hours.";
// Plan 8 H6: security hardening (`bad_characters` is Plan 4's sentence, shared)
Object.assign(MESSAGES, {
	too_many_attempts: TOO_MANY_CODES_TEXT,
	cross_site: 'This request came from another site and was blocked. Reload the page and try again.'
});
// Plan 8 H4: which limit answered `429 rate_limited` (the body's `limit`), each with its own words.
Object.assign(MESSAGES, {
	rate_limited_record: RECORD_LIMIT_TEXT,
	rate_limited_schedule: "You're changing the schedule very quickly. Wait a second and try again.",
	rate_limited_export:
		"You've exported 20 decision histories in the last hour. Wait a little and try again.",
	rate_limited_privacy:
		"You've made 10 personal-data exports or erasures in the last hour. Wait a little and try again.",
	rate_limited_signin: 'Several wrong codes have been entered for this account. Wait a little, then enter your code again.'
});

/** `rate_limited_{limit}` for a 429 that says which limit refused it; otherwise the code itself. */
export function rateLimitKey(body: unknown): string {
	const b = (body ?? {}) as { error?: unknown; limit?: unknown };
	const error = typeof b.error === 'string' ? b.error : '';
	if (error === 'rate_limited' && typeof b.limit === 'string' && /^[a-z]+$/.test(b.limit)) {
		return `rate_limited_${b.limit}`;
	}
	return error;
}
// Plan 6: client home and progress
Object.assign(MESSAGES, {
	contact_not_eligible: 'That person cannot be the client contact. Choose a studio lead who can post notes.',
	note_sending_off: 'Sending notes to the client is not switched on yet.',
	nothing_to_send: 'Write a note first: an empty note cannot be sent.',
	no_client_login: 'Nobody at the client has a login on this project yet, so there is nobody to send it to.',
	invalid_expected_on: 'Pick an expected date from today on, and write the reason with it.'
});
// E2E fix FX2
Object.assign(MESSAGES, {
	request_withdrawn: 'The studio withdrew this request, so there is nothing to decide.',
	end_date_required: 'A freelancer needs an end date for their access.',
	duplicate_holiday: 'Two holidays are on the same day. Keep one of them.',
	holiday_in_past: 'That day has already passed, so it cannot be added as a holiday.',
	too_many_items: 'A template can hold up to 50 milestones.',
	too_many_assignees: 'A milestone can have up to 20 people.',
	item_has_comments: 'That file has comments on it, so it cannot be removed. Upload a new file for it instead.',
	not_attached: 'The file is uploaded, but it is not in the version. Add it from the uploaded files.',
	version_not_found: 'That version was deleted while the file was uploading. Add the file to another version.',
	idempotency_key_reused: 'That request was already used for something else. Reload the page and try again.',
	request_in_progress: 'That is still being saved. Wait a moment.',
	already_saved: 'That was already saved. Reload the page to see it.'
});

// E2E fix round FX3: review, planning and concurrency rules
Object.assign(MESSAGES, {
	delivery_by_release:
		'The final delivery is done when the files are delivered, and reopens only when they are taken back.',
	milestone_changed: 'Someone else just changed this milestone. The page is refreshed; check it and try again.',
	client_drafting:
		'The client is still writing on the version they have. Try again later, or ask the Lead Artist.',
	share_pending: 'This milestone has a share that goes out in a few minutes. Undo that one first.',
	version_share_pending: 'This version goes to the client in a few minutes, so it can’t be changed. Whoever shared it or the Lead Artist can undo that.',
	qc_required: 'This project needs QC before sharing.',
	share_reason_too_long: 'Keep the reason to 300 characters.',
	access_ends: 'Saving this ends someone’s access to the project. Confirm to go ahead.',
	extra_round_waiting:
		'Your extra round is waiting for the studio. You can send more feedback once they answer.'
});

// Finishing round FIN-B (FUZZ-4, FUZZ-7): the text rule is one for every multi-line field (line
// breaks and tabs are fine, other control characters and direction overrides are not), and a number
// outside its range has one code. These replace the earlier, stale sentences of the same codes.
Object.assign(MESSAGES, {
	bad_characters: 'This text has a character that cannot be saved. Line breaks and tabs are fine; remove anything else that is not a letter, number, symbol or space.',
	agreement_bad_characters:
		'The note has a character that cannot be saved. Line breaks and tabs are fine; remove anything else that is not a letter, number, symbol or space.',
	withdraw_bad_characters:
		'The reason has a character that cannot be saved. Line breaks and tabs are fine; remove anything else that is not a letter, number, symbol or space.',
	invalid_note:
		'The note has a character that cannot be saved, or is too long (200 characters for the client note, 500 for other notes). Line breaks are fine.',
	invalid_reason:
		'Give a short reason in plain text: up to 500 characters for a date change, 300 when erasing or redacting data.',
	out_of_range: 'That number is outside what is allowed. Enter a smaller or larger number and try again.'
});

/** The sentence for `file_too_large`: finals may be 10 GB, every other file 2 GB. */
export const FINAL_TOO_LARGE_TEXT = 'This file is over 10 GB. Final files can be at most 10 GB; split it or compress it.';

// AI helper change cards (Task 3.3)
Object.assign(MESSAGES, {
	card_used: 'This change list was already used or replaced. Ask again to make a new one.',
	assistant_off: 'The helper is switched off. An admin can turn it on in Settings > AI helper.',
	card_expired: 'This change list expired after 30 minutes. Ask again to make a new one.',
	apply_interrupted: 'The changes were cut off part of the way. Check the pages before trying again.',
	invalid_choice: 'That choice is no longer on offer.',
	invalid_reason: 'Write the reason the client will read (up to 500 characters).'
});

/**
 * The sentence for one line a helper card could not apply: the portal's own words for its code and
 * status, the server's `message` for a code the portal has no sentence for.
 */
export function failedLineText(f: { status: number; code: string; limit?: string | null; message?: string }): string {
	if (f.status === 401) return SESSION_ENDED;
	if (f.status === 404) return "That doesn't exist, or you no longer have access to it.";
	if (f.status >= 500) return GENERIC_5XX;
	return MESSAGES[rateLimitKey({ error: f.code, limit: f.limit })] ?? MESSAGES[f.code] ?? (f.message || FALLBACK);
}
