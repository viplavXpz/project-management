<script lang="ts">
	import { tick } from 'svelte';
	import { page } from '$app/state';
	import { RECORD_LIMIT_TEXT, SESSION_ENDED } from '$lib/admin/errors';
	import { CORRECTION_HELP } from '$lib/help/links';

	/**
	 * The error for one form or card, shown right next to it (never at the top of the page).
	 * When a new message appears it is scrolled into view and announced. The same sentence is
	 * announced again on the next attempt as long as the caller clears the message first (callers
	 * of the mutate helper do): the alert is then inserted afresh, and screen readers read it.
	 * `attempt` forces the same for callers that set the same message twice in a row.
	 */
	let { message, id, attempt = 0 }: { message: string; id?: string; attempt?: number } = $props();
	let el: HTMLParagraphElement | undefined = $state();

	const signIn = $derived(`/sign-in?return_to=${encodeURIComponent(page.url.pathname + page.url.search)}`);

	$effect(() => {
		void attempt;
		if (message) tick().then(() => el?.scrollIntoView({ block: 'nearest', behavior: 'smooth' }));
	});
</script>

{#if message}
	{#key attempt}
		<p class="error-text form-message" role="alert" {id} bind:this={el} data-testid="form-message">
			<span class="mark" aria-hidden="true">!</span>
			{#if message === SESSION_ENDED}
				<span>Your session has ended. <a href={signIn} data-sveltekit-reload>Sign in again</a></span>
			{:else if message === RECORD_LIMIT_TEXT}
				<span
					>{message}
					<a href={CORRECTION_HELP} data-testid="record-limit-help">How to correct a decision recorded by mistake</a></span
				>
			{:else}
				<span>{message}</span>
			{/if}
		</p>
	{/key}
{/if}

<style>
	.form-message {
		display: flex;
		gap: var(--space-2);
		align-items: baseline;
		margin: var(--space-2) 0;
		overflow-wrap: anywhere;
	}
	.mark {
		font-weight: 700;
	}
</style>
