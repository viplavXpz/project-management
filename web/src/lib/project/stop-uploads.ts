/**
 * A draft is not shared while a file is still on its way to it, whoever sends it. When nobody will
 * finish that upload, whoever may share can stop waiting for it.
 */
import { postJson } from '$lib/api/client';
import { confirmAction } from '$lib/ui/confirm.svelte';
import { messageOf, type Mutator } from '$lib/ui/mutate.svelte';
import { uploaderNames } from './versions';

/** Asks, then ends the unfinished uploads. Answers the sentence to show ('' when all is well). */
export async function stopUploads(m: Mutator, projectId: string, versionId: string, names: readonly string[]): Promise<string> {
	const ok = await confirmAction({
		title: `Stop waiting for ${uploaderNames(names)}?`,
		body: 'What is still being sent to this draft is cancelled. The draft keeps the files it has.',
		confirmLabel: 'Stop waiting',
		cancelLabel: 'Keep waiting',
		danger: true
	});
	if (!ok) return '';
	const result = await m.run<{ stopped: number }>(
		() => postJson(fetch, `/api/projects/${encodeURIComponent(projectId)}/versions/${encodeURIComponent(versionId)}/stop-uploads`, {}),
		{ done: 'Not waiting any more' }
	);
	return messageOf(result, { confirmed: true });
}
