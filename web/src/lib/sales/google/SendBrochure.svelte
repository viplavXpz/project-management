<script lang="ts">
	/**
	 * Send brochure (design §8.5): one click with one brochure template, a small menu with several.
	 * The email goes from the rep's own address with the brochure file or link, and is written on
	 * the timeline. The status is not changed (MB only if the rep picks it).
	 *
	 * Once sent, one click sends the WhatsApp follow-up template the sales lead chose
	 * (`POST /api/sales/whatsapp/{id}/follow-up`, the usual WhatsApp rules).
	 */
	import { api, postJson, sendJson } from '$lib/api/client';
	import { FOLLOW_UP_WA_MESSAGES } from '../followups';
	import { toast } from '$lib/ui/toast.svelte';
	import { createMutator, messageOf } from '$lib/ui/mutate.svelte';
	import { WHY_NOT } from './composer';
	import { brochureBlock } from './brochure';
	import type { EmailView } from './types';

	let { personId, button = true, ready = true, canEdit = false }: {
		personId: string;
		/** Draw the Send brochure button (false when the page's "…" menu starts it). */
		button?: boolean;
		/** Some brochure has a file or a link (the person's `brochure_ready`). */
		ready?: boolean;
		/** The caller can edit the brochure (the reason is then a link to it). */
		canEdit?: boolean;
	} = $props();

	const blocked = $derived(brochureBlock(ready, canEdit));

	const mutator = createMutator();
	let choices = $state<{ id: string; name: string }[]>([]);
	let menuOpen = $state(false);
	let loading = $state(false);
	/** After the brochure went: offer the WhatsApp follow-up, then say it went. */
	let sent = $state<{ first: string } | null>(null);
	let waSent = $state(false);

	async function send(templateId: string, view: EmailView) {
		menuOpen = false;
		const first = view.name.split(/\s+/)[0] || view.name;
		const result = await mutator.run(() => postJson(fetch, `/api/sales/email/${personId}/brochure`, { template_id: templateId }), {
			done: `Brochure sent to ${first} (${view.address})`,
			invalidate: false,
			messages: {
				...WHY_NOT,
				brochure_has_no_file: 'This brochure has no file or link yet. Ask the sales lead to add one.'
			}
		});
		if (result.status === 'error') toast(messageOf(result), 'error');
		else if (result.status === 'ok') {
			sent = { first };
			waSent = false;
		}
	}

	async function followUp() {
		if (!sent || mutator.busy) return;
		const first = sent.first;
		const result = await mutator.run(() => sendJson(fetch, 'POST', `/api/sales/whatsapp/${personId}/follow-up`), {
			done: `WhatsApp follow-up sent to ${first}`,
			invalidate: false,
			messages: FOLLOW_UP_WA_MESSAGES
		});
		if (result.status === 'error') toast(messageOf(result), 'error');
		else if (result.status === 'ok') waSent = true;
	}

	let lastView: EmailView | null = null;

	/** Start sending: one click with one brochure, a small menu with several. */
	export async function start() {
		if (loading || mutator.busy) return;
		if (blocked) {
			toast(`${blocked.why}.`, 'error');
			return;
		}
		loading = true;
		try {
			const res = await api(fetch, `/api/sales/email/${personId}`);
			if (!res.ok) {
				toast('The brochure could not be sent. Try again.', 'error');
				return;
			}
			const view = (await res.json()) as EmailView;
			lastView = view;
			if (!view.can_send) {
				toast(WHY_NOT[view.why_not ?? ''] ?? 'Email cannot be sent to this person.', 'error');
				return;
			}
			// Only a brochure with something to send is offered.
			const brochures = view.templates.filter((t) => t.kind === 'brochure' && (t.has_attachment || !!t.link));
			if (brochures.length === 0) {
				toast('There is no brochure yet. Ask the sales lead to add one.', 'error');
			} else if (brochures.length === 1) {
				await send(brochures[0].id, view);
			} else {
				choices = brochures.map((b) => ({ id: b.id, name: b.name }));
				menuOpen = true;
			}
		} catch {
			toast('We could not reach the server. Check your connection and try again.', 'error');
		} finally {
			loading = false;
		}
	}
</script>

<span class="brochure">
	{#if button}<button
		type="button"
		class="btn quiet"
		onclick={start}
		aria-haspopup={choices.length > 1 ? 'menu' : undefined}
		aria-expanded={choices.length > 1 ? menuOpen : undefined}
		aria-disabled={loading || mutator.busy || blocked ? 'true' : undefined}
		aria-describedby={blocked ? `brochure-why-${personId}` : undefined}
		data-testid="send-brochure">Send brochure</button
	>{#if blocked}{#if blocked.href}<a class="why" id="brochure-why-{personId}" href={blocked.href} data-testid="brochure-why">{blocked.why}</a>{:else}<span class="why" id="brochure-why-{personId}" data-testid="brochure-why">{blocked.why}</span>{/if}{/if}{/if}
	{#if menuOpen}
		<ul class="menu" role="menu" aria-label="Which brochure">
			{#each choices as c (c.id)}
				<li role="none">
					<button type="button" role="menuitem" onclick={() => lastView && send(c.id, lastView)}>{c.name}</button>
				</li>
			{/each}
			<li role="none"><button type="button" role="menuitem" onclick={() => (menuOpen = false)}>Cancel</button></li>
		</ul>
	{/if}
	{#if sent}
		<span class="after" data-testid="brochure-sent">
			<span role="status">{waSent ? 'Brochure and WhatsApp sent.' : 'Brochure sent.'}</span>
			{#if !waSent}
				<button
					type="button"
					class="btn quiet"
					onclick={followUp}
					aria-disabled={mutator.busy ? 'true' : undefined}
					data-testid="whatsapp-follow-up">Send WhatsApp follow-up</button
				>
			{/if}
		</span>
	{/if}
</span>

<style>
	.why {
		font: var(--t-label);
		color: var(--text-2);
		align-self: center;
	}
	.brochure {
		position: relative;
		display: inline-flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
	}
	.after {
		display: inline-flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
		color: var(--text-2);
	}
	.menu {
		position: absolute;
		z-index: 10;
		top: 100%;
		left: 0;
		min-width: 14rem;
		margin: var(--space-1) 0 0;
		padding: var(--space-1);
		list-style: none;
		background: var(--surface-2);
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
	}
	.menu button {
		width: 100%;
		text-align: left;
		padding: var(--space-2) var(--space-3);
		background: none;
		border: 0;
		cursor: pointer;
	}
	.menu button:hover,
	.menu button:focus-visible {
		background: var(--surface-3);
	}
</style>
