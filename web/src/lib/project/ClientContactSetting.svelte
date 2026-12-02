<script lang="ts">
	/**
	 * "Client contact": which studio person the client sees as "Your contact" on their project page
	 * (Plan 6 S2). The client sees a name and an email button, nothing else. Read-only without
	 * `project.edit`, and the picker needs `people.view_artist_names` (the list is names).
	 */
	import { onMount } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { contactWarning } from './contact';
	import type { ContactView } from './types';

	let { id, contact }: { id: string; contact: ContactView } = $props();

	let ready = $state(false);
	onMount(() => (ready = true));
	const mutator = useMutator();
	const waiting = $derived(mutator.busy ? 'true' : undefined);

	const current = $derived(contact.contact?.user_id ?? '');
	let chosen = $state<string | null>(null);
	const value = $derived(chosen ?? current);
	let message = $state('');
	const warning = $derived(contactWarning(contact.contact));
	const candidates = $derived(contact.candidates ?? []);
	const editable = $derived(contact.can_set && contact.candidates != null);

	async function save(event: SubmitEvent) {
		event.preventDefault();
		message = '';
		const result = await mutator.run(
			() => sendJson(fetch, 'PUT', `/api/projects/${id}/contact`, { user_id: value || null }),
			{ done: value ? 'Client contact saved.' : 'Client contact cleared.' }
		);
		if (result.status === 'ok') chosen = null;
		message = messageOf(result);
	}
</script>

<section class="card" aria-label="Client contact" data-testid="contact-setting">
	<h2>Client contact</h2>
	<p class="muted">The client sees this person's name and an email button on their project page.</p>
	{#if warning}<p class="warn" data-testid="contact-warning"><span aria-hidden="true">!</span> {warning}</p>{/if}
	{#if editable}
		<form onsubmit={save} oninput={() => (message = '')} novalidate>
			<label for="contact-pick" class="muted">Contact</label>
			<div class="inline">
				<select
					id="contact-pick"
					class="input"
					value={value}
					onchange={(e) => (chosen = e.currentTarget.value)}
				>
					<option value="">No contact</option>
					{#each candidates as c (c.user_id)}
						<option value={c.user_id}>{c.name}</option>
					{/each}
				</select>
				<button
					type="submit"
					class="btn secondary"
					disabled={!ready || value === current}
					aria-disabled={waiting}>Save contact</button
				>
			</div>
			<FormMessage {message} />
		</form>
	{:else}
		<p data-testid="contact-readonly">{contact.contact ? contact.contact.name : 'No contact set.'}</p>
	{/if}
</section>

<style>
	.inline {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
	}
	.inline .input {
		flex: 1;
		min-width: 12rem;
		min-height: 44px;
	}
	.warn {
		color: var(--warning);
		font-weight: 600;
	}
</style>
