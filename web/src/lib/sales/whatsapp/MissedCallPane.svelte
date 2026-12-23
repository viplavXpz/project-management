<script lang="ts">
	/** A missed call waiting in the Inbox: when, and a button to call back (lane C's menu item). */
	import { askingFirst } from '../calls/calling-hours.svelte';
	import { callItem } from '../calls/menu';
	import { waitingText } from './inbox';
	import type { InboxItem } from './types';

	let { item }: { item: InboxItem } = $props();

	const wait = $derived(item.channels.find((c) => c.channel === 'call'));
	// Outside the lead's calling hours the call back asks first (the Inbox does not send the lead's
	// hours: the lead is read on the press).
	const back = $derived.by(() => {
		if (!item.main_phone) return null;
		const who = { id: item.person_id, name: item.name, company_name: item.company_name ?? null, do_not_contact: item.do_not_contact, whatsapp_opt_out: item.whatsapp_opt_out };
		const number = { id: item.main_phone.id, e164: item.main_phone.e164, is_main: true, valid: item.main_phone.valid };
		return askingFirst(callItem(who, number), who);
	});
</script>

<section class="missed" aria-label="Missed call" data-testid="missed-call">
	<p class="line">{item.name} called{wait ? `, waiting ${waitingText(wait.at)}` : ''}.</p>
	{#if item.main_phone}<p class="muted">{item.main_phone.e164}</p>{/if}
	{#if back}
		<button type="button" class="btn" disabled={back.disabled} onclick={() => back.run()} data-testid="call-back">Call back</button>
		{#if back.reason}<p class="muted">{back.reason}</p>{/if}
	{:else}
		<p class="muted">There is no number to call back.</p>
	{/if}
</section>

<style>
	.missed {
		display: grid;
		gap: var(--space-2);
		justify-items: start;
		padding: var(--space-4);
	}
	p {
		margin: 0;
	}
</style>
