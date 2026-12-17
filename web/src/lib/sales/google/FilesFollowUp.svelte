<script lang="ts">
	/**
	 * After an email that carried a template's files (the brochure), one click sends the WhatsApp
	 * follow-up template the sales lead chose (`POST /api/sales/whatsapp/{id}/follow-up`, the
	 * usual WhatsApp rules). It was Send brochure's second step until 17 Dec, when the brochure
	 * became an email template with its PDF.
	 */
	import { sendJson } from '$lib/api/client';
	import { toast } from '$lib/ui/toast.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { FOLLOW_UP_WA_MESSAGES } from '../followups';

	let { personId, first }: { personId: string; /** The person's first name. */ first: string } = $props();

	const mutator = createMutator();
	let waSent = $state(false);

	async function followUp() {
		if (mutator.busy || waSent) return;
		const result = await mutator.run(() => sendJson(fetch, 'POST', `/api/sales/whatsapp/${personId}/follow-up`), {
			done: `WhatsApp follow-up sent to ${first}`,
			invalidate: false,
			messages: FOLLOW_UP_WA_MESSAGES
		});
		if (result.status === 'error') toast(messageOf(result), 'error');
		else if (result.status === 'ok') waSent = true;
	}
</script>

<p class="after" data-testid="files-sent">
	<span role="status">{waSent ? 'Email and WhatsApp sent.' : 'Email sent with its files.'}</span>
	{#if !waSent}
		<button type="button" class="btn quiet small" onclick={followUp} aria-disabled={mutator.busy ? 'true' : undefined} data-testid="whatsapp-follow-up"
			>Send WhatsApp follow-up</button
		>
	{/if}
</p>

<style>
	.after {
		margin: 0;
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
		color: var(--text-2);
	}
</style>
