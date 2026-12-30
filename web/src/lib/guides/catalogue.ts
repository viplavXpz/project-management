import type { GuideDef } from './types';

const PROJECT = '/projects/[id]';
const VERSIONS = '/projects/[id]/versions';

/** The sales guides on Help (UI round 2, no. 14: a rep found only "There is no guide for your work
 *  here yet"): short articles, in the order of a call. */
export const SALES_GUIDES: { title: string; href: string }[] = [
	{ title: 'Calling a lead', href: '/help/calling-a-lead' },
	{ title: 'Logging how the call went', href: '/help/logging-a-call' },
	{ title: 'Booking a meeting', href: '/help/booking-a-meeting' }
];

/**
 * Every walk-through, in the order the Help lists show them. Each points at a real button through
 * its `data-guide` mark (the marks sit in the components behind each step). `when` is one plain
 * line the helper reads to choose between them; step text uses the button labels as they appear.
 */
export const GUIDES: GuideDef[] = [
	{
		id: 'add-files',
		title: 'Add files for client review',
		when: 'Use when someone wants to put new files into a project for the client to review.',
		needs: 'version.upload',
		steps: [
			{ page: VERSIONS, target: 'add-files', text: 'Press Add files on the milestone these files belong to, then choose them from your computer.' },
			{ page: VERSIONS, target: 'draft-row', text: 'Your files wait in a draft. Open it to check them. The client sees nothing until you share it.' }
		]
	},
	{
		id: 'share-version',
		title: 'Share a version with the client',
		when: 'Use when someone wants the client to see a draft version and give feedback on it.',
		needs: 'version.share',
		steps: [
			{ page: VERSIONS, target: 'draft-row', text: 'Open the draft you want to share.', waitFor: 'navigation' },
			{ page: '/projects/[id]/versions/[vid]', target: 'share', text: 'Press Share with client.', waitFor: 'click' },
			{
				page: '/projects/[id]/versions/[vid]',
				target: 'share-confirm',
				text: 'Check who will see it, then press Share with client again. The client gets it after a short wait, and Undo sharing takes it back.'
			}
		]
	},
	{
		id: 'send-plan',
		title: 'Send the plan',
		when: 'Use when someone wants the client to see and confirm the project plan (its milestones and dates).',
		needs: 'plan.send',
		steps: [
			{ page: PROJECT, target: 'send-plan', text: 'This list says what the plan still lacks. When it is right, press Send plan: the client is asked to confirm it.' }
		]
	},
	{
		id: 'invite-client',
		title: 'Invite a client person',
		when: 'Use when someone wants a person at the client to be able to sign in and see the project.',
		needs: 'client.invite',
		steps: [
			{ page: PROJECT, target: 'tab-team', text: 'Press the Team tab to see who is on this project.', waitFor: 'click' },
			{ page: PROJECT, target: 'invite', text: 'Fill in their name, their email (a WhatsApp number too if you like) and their role, then press Send invitation.' }
		]
	},
	{
		id: 'assign-artists',
		title: 'Put artists on milestones',
		when: 'Use when someone wants to say which artists work on which milestone.',
		needs: 'task.assign',
		steps: [
			{
				page: PROJECT,
				target: 'assign',
				text: 'Press the people of a milestone and tick the artists who work on it. It saves when you close the list. On a phone, press the milestone first.'
			}
		]
	},
	{
		id: 'record-decision',
		title: "Record a client's decision made outside the portal",
		when: 'Use when the client agreed, asked for a change or gave feedback by phone or message, and the studio needs it in the portal.',
		needs: 'client_decision.record',
		steps: [
			{ page: PROJECT, target: 'record-decision', text: "Press Record the client's answer to record what the client told you. Before the plan is sent it is under “…” here.", waitFor: 'click' },
			{ page: PROJECT, target: 'said-record', text: 'Choose what they said, then press the button at the bottom to record it. It stays in the history.' }
		]
	},
	{
		id: 'move-dates',
		title: "Move a milestone's dates",
		when: 'Use when a milestone needs a new start or end day.',
		needs: 'milestone.edit',
		steps: [
			{ page: PROJECT, target: 'milestone-dates', text: 'Press the dates of the milestone and choose the new first and last day. On a phone, press the milestone first.' }
		]
	},
	{
		id: 'upload-fix',
		title: 'Upload a new version that fixes comments',
		when: 'Use when an artist has made the changes the client asked for and needs to upload the new files.',
		needs: 'version.upload',
		steps: [
			{ page: '/my-work', target: 'upload-fix', text: 'Press Upload on the film the comments are about, choose the new files, and say which comments they fix.' }
		]
	},
	{
		id: 'mark-fix-done',
		title: 'Mark a fix done',
		when: 'Use when an artist has made a change the client asked for and wants to tick it off.',
		needs: 'work.status_own',
		steps: [
			{ page: '/my-work', target: 'fix-status', text: 'Press the status of a comment and choose Done. It stays "Done, waiting for the next version" until you upload one.' }
		]
	},
	{
		id: 'final-files',
		title: "Find a project's final files",
		when: 'Use when someone wants to find or download the finished files of a project.',
		steps: [
			{ page: PROJECT, target: 'tab-files', text: 'Press Files.', waitFor: 'click' },
			{ page: '/projects/[id]/files', target: 'final-files', text: 'The final files are here, once the project is delivered.' }
		]
	}
];
