<!--
	The client's answer to one change (D16, M5, M10), two buttons of equal weight. Made in this version:
	**Looks good** (kept with the team until the next send or approval; press again to take it back) and
	**Not yet**, which opens the comment box on the old mark. Not made yet: **Fine without it** (only
	remembered here) and **Still want it**, which adds a comment. A declined change has the same two. Each answer calls `onanswered`.
-->
<script lang="ts">
	import { sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import type { Change } from './room-rules';

	let {
		projectId,
		change,
		onnotyet,
		onfine,
		onchangeanswer,
		onanswered
	}: {
		projectId: string;
		change: Change;
		/** "Not yet" and "Still want it": the page opens the comment box. */
		onnotyet: (id: string) => void;
		onfine: (id: string, on: boolean) => void;
		/** Looks good after Not yet: take the unsent comment back. Answers why not, or ''. */
		onchangeanswer?: (change: Change) => Promise<string>;
		onanswered?: () => void;
	} = $props();

	const mutator = useMutator();
	let message = $state('');
	const name = $derived(`change ${change.number ?? ''}`.trim());

	async function good() {
		message = '';
		if (change.answer === 'not_yet' && onchangeanswer) {
			message = await onchangeanswer(change);
			if (!message) onanswered?.();
			return;
		}
		if (!change.made) {
			onfine(change.id, change.answer !== 'fine');
			return onanswered?.();
		}
		const result = await mutator.run(
			() => sendJson(fetch, 'PUT', `/api/projects/${projectId}/comments/${change.id}/verdict`, { verified: change.answer !== 'good' }),
			{ invalidate: false }
		);
		if (result.status === 'ok') onanswered?.();
		else if (result.status === 'error') message = messageOf(result);
	}
</script>

<div class="verdicts" role="group" aria-label="Answer {name}">
	<button
		type="button"
		class="btn quiet"
		aria-pressed={change.answer === 'good' || change.answer === 'fine'}
		aria-disabled={mutator.busy ? 'true' : undefined}
		onclick={() => !mutator.busy && good()}>{change.made ? 'Looks good' : 'Fine without it'}</button
	>
	<button
		type="button"
		class="btn quiet"
		aria-pressed={change.answer === 'not_yet'}
		aria-disabled={mutator.busy ? 'true' : undefined}
		onclick={() => !mutator.busy && change.answer !== 'not_yet' && onnotyet(change.id)}>{change.made ? 'Not yet' : 'Still want it'}</button
	>
</div>
<FormMessage {message} />

<style>
	.verdicts {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: var(--space-2);
		max-width: 24rem;
	}
	.btn {
		padding: 0 var(--space-2);
	}
	.btn[aria-pressed='true'],
	.btn[aria-pressed='true']:hover {
		background: var(--text-strong);
		color: var(--bg);
		border-color: var(--text-strong);
	}
</style>
