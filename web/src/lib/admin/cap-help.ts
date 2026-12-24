/**
 * One plain line under each tick on a role's page: what the right lets a person do. The server's
 * catalogue gives only a key and a short label, so the lines live here, by key. A right with no line
 * here shows no help (never a made-up one). Plain words, no insider terms; "the client" is the
 * customer who ordered the work.
 */
export const CAP_HELP: Readonly<Record<string, string>> = {
	'project.view': 'See the projects they are part of, and their pages.',
	'project.create': 'Start a new project and choose its client.',
	'project.edit': 'Change a project\u2019s name, dates, client and settings.',
	'project.archive': 'Put a finished project away, and bring it back.',
	'milestone.edit': 'Add, change and remove the steps of a project\u2019s plan.',
	'milestone.view_internal_work': 'See the studio\u2019s own steps that the client does not see.',
	'task.edit': 'Add, change and remove tasks.',
	'task.assign': 'Choose who does a task.',
	'plan.send': 'Send the plan to the client for them to confirm.',
	'plan.confirm': 'Confirm the dates the studio proposes.',
	'date_change.request': 'Ask the client to agree to a new date.',
	'date_change.decide': 'Agree to or turn down a new date.',
	'client_decision.record': 'Write down a decision the client gave by phone or email.',
	'delay_flag.view': 'See which work is running late.',
	'studio_note.post': 'Leave a note that only the studio sees.',
	'work.status_own': 'Mark their own work as started or done.',
	'schedule.view_all': 'See everyone\u2019s work on the Schedule, not just their own.',
	'schedule.edit': 'Move work around on the Schedule.',
	'version.view_internal': 'See versions that have not been shared with the client.',
	'version.view_shared': 'See the versions that have been shared.',
	'version.upload': 'Add a new version of the work.',
	'version.share': 'Show a version to the client: only on projects they started or are the contact for, unless the role sees all.',
	'version.approve': 'Approve a version as final.',
	'comment.create': 'Write comments on a version.',
	'comment.assign': 'Hand a comment to someone to deal with.',
	'comment.resolve_own': 'Mark their own comments as dealt with.',
	'comment.resolve_any': 'Mark anyone\u2019s comment as dealt with.',
	'feedback.send': 'Send the client\u2019s comments to the studio as a round of feedback.',
	'round.mark_not_counted': 'Say a round of feedback should not count against the client\u2019s rounds.',
	'extra_round.request': 'Ask for a feedback round beyond those agreed.',
	'extra_round.decide': 'Agree to or turn down an extra feedback round.',
	'watermark.manage': 'Choose the watermark shown on shared versions.',
	'files.view_internal': 'See files that are only for the studio.',
	'brief.upload': 'Add brief files, logos and references.',
	'final.upload': 'Add the final files for the client to download.',
	'final.download': 'Download the final files.',
	'people.view_artist_names': 'See which artists work on a project.',
	'people.view_client_contacts': 'See the client\u2019s people and their contact details.',
	'client.invite': 'Invite colleagues of the client to a project.',
	'users.manage': 'Invite people, change their roles and switch them off. Gives control of who can sign in.',
	'roles.manage': 'Create and change roles, including this one. Gives control of everyone\u2019s access.',
	'settings.manage': 'Change the studio\u2019s settings, health checks and the AI helper.',
	'audit.view': 'Read the record of who did what.',
	'preview_as.use': 'See the app exactly as another person or role sees it, read-only.',
	'notify.digest': 'Get the daily summary of the studio.',
	'alerts.receive': 'Get a message when something in the system needs attention.',
	'history.export': 'Download a project\u2019s record of client decisions.',
	'sales.use': 'Open the Sales area.',
	'sales.see_all': 'See every lead and company, not just their own.',
	'sales.assign': 'Give leads to reps and move them between reps.',
	'sales.import': 'Bring in lists of leads.',
	'sales.settings': 'Change the sales settings: statuses, rules and templates.',
	'sales.numbers': 'See the team\u2019s numbers.',
	'sales.recordings_all': 'Listen to any rep\u2019s call recording.',
	'sales.calling_admin': 'Set up calling for reps.',
	'assistant.use': 'Ask the AI helper questions.'
};

/** The help line for a right, or an empty string when there is none. */
export function capHelp(key: string): string {
	return CAP_HELP[key] ?? '';
}
