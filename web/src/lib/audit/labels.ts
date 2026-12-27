/**
 * What an audit entry says, in words (Admin audit viewer, Plan 8 H2). One entry per action key.
 * An action that has no label shows its raw key, so a new action is never hidden. Later plans
 * append their labels here (Plans 6 and 7 did); `labels.test.ts` fails when an action key found
 * in the crates has neither a label nor a place in `RAW_KEYS`.
 */
export const LABELS: Record<string, string> = {
	// People, roles and access
	'bootstrap.first_admin_invited': 'Invited the first Admin',
	'bootstrap.invitation_refreshed': 'Refreshed the first Admin invitation',
	'invitation.created': 'Sent an invitation',
	'invitation.resent': 'Sent an invitation again',
	'invitation.revoked': 'Cancelled an invitation',
	'invitation.accepted': 'Accepted an invitation',
	'role.created': 'Created a role',
	'role.updated': 'Changed a role',
	'role.deleted': 'Deleted a role',
	'user.role_changed': "Changed a person's role",
	'user.access_end_changed': "Changed a person's access end date",
	'user.deactivated': 'Deactivated a person',
	'user.reactivated': 'Reactivated a person',
	'user.deleted': 'Deleted a person',
	'user.sign_in_lock_cleared': "Cleared a person's sign-in lock",
	'user.assignments_removed': "Removed a person's project assignments",
	'company.created': 'Added a company',
	'company.updated': "Changed a company's details",
	'company.became_client': 'A company became a client',
	'company.merged': 'Merged two companies',
	'user.made_staff': 'Made a freelancer a staff member',
	'user.made_freelancer': 'Made a staff member a freelancer',
	'project_member.guest_added': 'Let a colleague in to work on passed on comments',
	'project_member.removed': 'Removed a person from a project',
	'project_member.released': 'Released a person from a project',
	'project_member.role_changed': "Changed a person's role on a project",

	// Plans and projects
	'project.created': 'Created a project',
	'project.updated': 'Changed project details',
	'project.archived': 'Archived a project',
	'project.unarchived': 'Restored a project from the archive',
	'project.contact_set': 'Changed the client contact',
	'project.media_settings_changed': 'Changed media settings',
	'plan.sent': 'Sent the plan to the client',
	'plan.question_asked': 'Asked about the plan',
	'plan.question_answered': 'Marked a question about the plan answered',
	'plan.confirmed': 'Plan confirmed',
	'template.created': 'Saved a milestone template',
	'template.applied': 'Started a project from a template',
	'template.deleted': 'Deleted a milestone template',
	'milestone.created': 'Added a milestone',
	'milestone.deleted': 'Deleted a milestone',
	'milestone.reordered': 'Reordered milestones',
	'milestone.order_set': 'Changed how the milestones are ordered (by date or by hand)',
	'task.created': 'Added a task',
	'task.deleted': 'Deleted a task',
	'studio_note.posted': 'Posted a studio note',

	// Dates and schedule
	'date_change.requested': 'Asked for a date change',
	'date_change.approved': 'Decided a date change',
	'date_change.declined': 'Declined a date change',
	'date_change.withdrawn': 'Withdrew a date change request',
	'delay_flag.created': 'The client flagged a delay',
	// 0126-0128: delays and pauses.
	'dates.shifted': 'Moved dates after a delay',
	'dates.kept': 'Kept the dates after a delay',
	'dates.asked': 'Asked the client to approve new dates',
	'project.paused': 'Put the project on hold',
	'project.resumed': 'Picked the project up again',
	'delay_flag.settled': 'Kept the dates after a client delay',
	'calendar.updated': 'Changed the working calendar',
	'milestone.updated': 'Changed a milestone',
	'milestone.assigned': 'Changed who is assigned to a milestone',
	'task.updated': 'Changed a task',
	'task.status': 'Changed a task status',

	// Review
	'milestone.status': 'Milestone status changed',
	'review.reopened': 'Reopened a review',
	'comment.created': 'Wrote a comment',
	'comment.edited': 'Edited a comment',
	'comment.logged': 'Logged a comment for the client',
	'comment.status_changed': 'Changed a comment status',
	'comment.assigned': 'Assigned a comment',
	'comment.auto_assigned': 'Gave a comment to its artist automatically',
	'comments.handed_over': 'Passed comments on to a colleague',
	'comment.unassigned': 'Unassigned a comment',
	'comment.addressed_marked': 'Marked a comment as addressed',
	'comment.addressed_unmarked': 'Unmarked a comment as addressed',
	'qc.requested': 'Asked a colleague for QC',
	'qc.answered': 'Answered a QC request',
	'qc.withdrawn': 'Took back a QC request, or its checker left',
	'qc.reset': 'QC no longer counts: the version changed, was shared or went away',
	'conflict.flagged': 'Flagged conflicting comments',
	'conflict.cleared': 'Cleared a conflict flag',
	'round.sent': 'Sent a review round',
	'round.added': 'Added comments to a review round',
	'comment.done': 'Marked a comment done or not done',
	'comment.disagreed': 'Disagreed with a comment, or no longer',
	'round.not_counted': 'Did not count a review round',
	'extra_round.requested': 'Asked for an extra review round',
	'extra_round.approved': 'Decided an extra review round',
	'extra_round.declined': 'Declined an extra review round',
	'items.approved': 'Approved items of a version',
	'verdicts.sent': 'Sent verdicts on a version',
	'version.approved': 'Approved a version',

	// Files
	'file.uploaded': 'Uploaded a file',
	'file.deleted': 'Deleted a file',
	'file.reprocessed': 'Processed a file again',
	'file.downloaded': 'Downloaded a file',
	'brief.updated': 'Changed the brief',
	'brief.deleted': 'Removed a brief file',
	'model_view.changed': 'Changed a 3D view',
	'slot.created': 'Added an item',
	'slot.renamed': 'Renamed an item',
	'slot.deleted': 'Deleted an item',
	'version.created': 'Created a version',
	'version.updated': 'Changed a version',
	'version.deleted': 'Deleted a version',
	'version.released': 'Released the final delivery',
	'version.withdrawn': 'Took the final files back',
	'project.sharing_changed': 'Changed who shares and whether QC is needed',
	'version.share_requested': 'Pressed share, the client gets it after the wait',
	'version.share_undone': 'Undid a share before the client got it',
	'version.share_failed': 'Could not share a version when its time came',
	'version.shared': 'Shared a version with the client',
	'version.unshared': 'Took a version back from the client',
	'version.uploads_stopped': 'Stopped waiting for files',
	'watermark.changed': 'Changed the watermark',

	// Preview
	'preview.started': 'Started previewing as someone',
	'preview.viewed': 'Viewed a screen while previewing',
	'preview.ended': 'Stopped previewing',

	// Notifications (Plan 7)
	'notification_prefs.updated': 'Changed notification settings',
	'whatsapp.opted_out': 'Opted out of WhatsApp messages',
	'whatsapp.opted_in': 'Opted in to WhatsApp messages',
	'notification.failed_permanently': 'A notification could not be delivered',
	'notify.email_resumed': 'Resumed notification emails',

	// Plan 8 (H3 history export, H5 personal data and project media)
	'history.exported': "Exported a project's decision history",
	'privacy.exported': "Exported a person's data",
	'privacy.erased': "Erased a person's data",
	'privacy.note_redacted': 'Removed a note at the request of the person it names',
	'project.media_deleted': "Deleted an archived project's media",
	'project.media_restored': "Restored an archived project's media",

	// Sales CRM
	'sales.owner_changed': 'Moved sales leads to another rep',
	'sales.contact_flag_changed': "Turned a lead's Do not contact or an opt-out on or off",
	'sales.bulk_changed': 'Changed several sales leads at once',
	'sales.bulk_undone': 'Undid a change to several sales leads',
	'sales.settings_changed': 'Changed a sales setting',
	'sales.role_changed': "Changed someone's sales role",
	'sales.takes_leads_changed': 'Changed whether an Admin takes sales leads',
	'sales.cover_started': 'Set a rep to cover for another',
	'sales.cover_ended': 'Ended a sales cover',
	'sales.handed_over': "Handed a rep's leads to another rep",
	'sales.rep_market_changed': "Changed an SDR's market",
	'sales.market_changed': "Changed a lead's market",
	'sales.list_market_changed': "Changed a list's market",
	'sales.list_archived': 'Archived a list of sales leads',
	'sales.list_unarchived': 'Brought back an archived list of sales leads',
	'sales.recording.played': 'Played a call recording',
	'sales.calling_user_provisioned': 'Set a rep up for calling',
	'sales.calling_user_changed': "Changed a rep's calling setup",
	'sales.import_started': 'Started an import of sales leads',
	'sales.import_undone': 'Undid an import of sales leads',
	'sales.import_closed_safe': "Closed the safe conflicts of an import's review",
	'sales.apollo_fetch_started': 'Asked Apollo for missing emails or phone numbers',
	'sales.onboarded': 'Onboarded a sales company as a client',
	'sales.exported': 'Exported the sales numbers',

	// Operations
	'job.replayed': 'Ran a background job again',
	'ops.test_alert': 'Sent a test alert from the System page',
	// AI helper
	'assistant.settings_changed': 'Changed the AI helper settings'
};

/**
 * Keys the source scan in `labels.test.ts` finds near audit code that are not audit actions at
 * all (so they never need a label). Nothing else belongs here: a real action gets a label.
 */
export const RAW_KEYS: readonly string[] = [
	'preview_as.use',
	// Plan 7: an outbox action (a forwarded WhatsApp reply), never written to the audit log.
	'whatsapp.inbound',
	// Transaction settings the audit code reads (who acts, and "via the AI helper"), not actions.
	'app.user_id',
	'app.via_assistant'
];

/** The sentence for an action; the raw key when no label exists. `data` refines a few actions. */
export function actionLabel(action: string, data?: Record<string, unknown> | null): string {
	if (action === 'studio_note.posted' && data?.send_to_client === true) {
		return 'Posted a studio note and sent it to the client';
	}
	// Audit 23 Dec, round 4 (7.3): the same entry is written when someone's last work goes while
	// a check or passed-on comments are still theirs.
	if (action === 'project_member.guest_added' && data?.reason === 'review_work_open') {
		return 'Kept on as a guest until their review work is done';
	}
	return LABELS[action] ?? action;
}

/** Whether `action` has a label (an unlabelled key is shown raw). */
export function hasLabel(action: string): boolean {
	return action in LABELS;
}
