<!--
	The client's check of an addressed comment (D16): **Looks good** (a draft mark, sent with the
	next send or approval; press again to take it back) and **Still needs work**, which opens the
	page's composer prefilled with the old anchor (`onreopen`; Slice A's Composer posts it to
	`…/comments/{cid}/reopen`). In the studio's Log mode, "Still needs work" logs a reopening
	comment instead (`onlog`).
-->
<script lang="ts">
	import { sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';

	let {
		projectId,
		commentId,
		label,
		checked = false,
		mode = 'client',
		onreopen,
		onlog,
		onchanged
	}: {
		projectId: string;
		commentId: string;
		/** "#4" (names the buttons for screen readers). */
		label: string;
		/** Already checked "looks good" (unsent). */
		checked?: boolean;
		/** `client` in the portal; `log` in the studio's Log client feedback mode. */
		mode?: 'client' | 'log';
		onreopen?: (commentId: string) => void;
		onlog?: (commentId: string) => void;
		onchanged?: () => void;
	} = $props();

	const mutator = useMutator();
	let message = $state('');

	async function looksGood() {
		message = '';
		const result = await mutator.run(
			() => sendJson(fetch, 'PUT', `/api/projects/${projectId}/comments/${commentId}/verdict`, { verified: !checked }),
			{ invalidate: false }
		);
		if (result.status === 'ok') onchanged?.();
		else if (result.status === 'error') message = messageOf(result);
	}
</script>

<div class="verdicts" role="group" aria-label="Check the change for {label}">
	{#if mode === 'client'}
		<button
			type="button"
			class="btn secondary"
			aria-pressed={checked}
			aria-disabled={mutator.busy}
			onclick={() => !mutator.busy && looksGood()}
		>
			{checked ? 'Looks good ✓' : 'Looks good'}
		</button>
		<button type="button" class="btn secondary" onclick={() => onreopen?.(commentId)}>Still needs work</button>
	{:else}
		<button type="button" class="btn secondary" onclick={() => onlog?.(commentId)}>
			Log "still needs work"
		</button>
	{/if}
	<FormMessage {message} />
</div>

<style>
	.verdicts {
		display: flex;
		flex-wrap: wrap;
		gap: 0.5rem;
	}
	.verdicts .btn {
		min-height: 44px;
	}
</style>
