import { confirmAction } from '$lib/ui/confirm.svelte';
import type { MutateResult } from '$lib/ui/mutate.svelte';

/**
 * STUDIO-2: the same consent the schedule asks (QA-2). When a change was refused with
 * `409 access_ends` (nothing was saved), name who would lose access to the project and ask.
 * `null` when the result is anything else.
 */
export async function askAccessEnds(result: MutateResult): Promise<boolean | null> {
	if (result.status !== 'error' || result.code !== 'access_ends' || !result.res) return null;
	const body = (await result.res.json().catch(() => null)) as { people?: { name: string }[] } | null;
	const names = (body?.people ?? []).map((p) => p.name);
	const who = names.length > 0 ? names.join(', ') : 'someone';
	return confirmAction({
		title: 'Before this changes: access ends',
		body: `This was the last work ${who} had on this project, so their access to it ends when you save.`,
		confirmLabel: 'Confirm and end access',
		danger: true
	});
}

/** The path of a delete, once the person agreed that it ends someone's access. */
export const withConsent = (path: string, accept: boolean) => (accept ? `${path}?accept_access_ends=true` : path);
