/**
 * What the empty Ask panel offers to try: three requests the person's rights let the helper do,
 * the changes first (AI helper audit, Phase 0: the panel says what it can do). No `$app/*` here.
 */

/** Each example and the right it needs (none: anyone with the helper). */
const EXAMPLES: { text: string; cap?: string }[] = [
	{ text: 'Create a project for Kestrel Foods called Spring film, delivering on 26 Feb', cap: 'project.create' },
	{ text: 'Add a Lighting milestone to this project, from 4 to 8 Jan', cap: 'milestone.edit' },
	{ text: 'Who is free to put on Modelling in this project?', cap: 'task.assign' },
	{ text: "What's due for me this week?" }
];

/** The panel's opening words. */
export const OPENING =
	'I can answer questions about your projects and work, show you how to do something, and prepare changes for you. Nothing changes until you press Confirm.';

/** Up to three requests to try, for someone holding `caps`. */
export function examples(caps: readonly string[] | null | undefined): string[] {
	const held = new Set(caps ?? []);
	return EXAMPLES.filter((e) => !e.cap || held.has(e.cap))
		.slice(0, 3)
		.map((e) => e.text);
}
