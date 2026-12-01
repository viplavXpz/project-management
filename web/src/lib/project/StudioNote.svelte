<script lang="ts">
	/**
	 * The studio's one-line note to the client, with "Also send to the client" (Plan 6 S2).
	 * The checkbox is unticked by default and after every save, and it is shown only when sending
	 * is switched on (`note_sending`, config `CLIENT_NOTIFICATIONS`) and the project has a client
	 * login. Plan 7 turns the ticked note into a message.
	 */
	import { onMount } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { fieldCopy, messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import type { ContactView, StudioProject } from './types';

	let {
		id,
		note,
		canPost,
		contact
	}: {
		id: string;
		note: StudioProject['studio_note'];
		canPost: boolean;
		/** `GET …/contact`: `note_sending` and `client_logins` decide the checkbox. */
		contact: ContactView | null;
	} = $props();

	let ready = $state(false);
	onMount(() => (ready = true));
	const mutator = useMutator();
	const waiting = $derived(mutator.busy ? 'true' : undefined);

	const canSend = $derived(!!contact?.note_sending && (contact?.client_logins ?? 0) > 0);
	// An untouched note follows what another producer saved.
	const noteCopy = fieldCopy(() => ({ body: note?.body ?? '' }));
	let sendToClient = $state(false);
	let message = $state('');

	async function save(event?: SubmitEvent, text = noteCopy.draft.body.trim()) {
		event?.preventDefault();
		message = '';
		const send = canSend && sendToClient && text !== '';
		const result = await mutator.run(
			() => sendJson(fetch, 'PUT', `/api/projects/${id}/note`, send ? { body: text, send_to_client: true } : { body: text }),
			{ done: send ? 'Saved. It is sent to the client too.' : text ? 'Note saved.' : 'Note cleared.' }
		);
		// Saved: the field shows what the client sees (trimmed) and the box is unticked again.
		if (result.status === 'ok') {
			noteCopy.reset();
			sendToClient = false;
		}
		message = messageOf(result);
	}
</script>

<section class="card note" aria-label="Studio note" id="studio-note-editor">
	<h2>Note to the client</h2>
	{#if canPost}
		<form onsubmit={save} oninput={() => (message = '')} novalidate>
			<label for="note" class="muted">One line the client sees on their project page</label>
			<div class="inline">
				<input id="note" class="field" type="text" maxlength="200" bind:value={noteCopy.draft.body} />
				<button type="submit" class="btn secondary" disabled={!ready} aria-disabled={waiting}>Save note</button>
				<button
					type="button"
					class="btn secondary"
					disabled={!ready || !note}
					aria-disabled={waiting}
					onclick={() => void save(undefined, '')}>Clear</button
				>
			</div>
			<p class="hint">{noteCopy.draft.body.length}/200</p>
			{#if canSend}
				<label class="send" for="note-send">
					<input id="note-send" type="checkbox" bind:checked={sendToClient} data-testid="note-send" />
					<span>Also send to the client</span>
				</label>
				<p class="hint">They get it by WhatsApp or email.</p>
			{/if}
			<FormMessage message={message} />
		</form>
	{:else}
		<p>{note?.body ?? 'No note.'}</p>
	{/if}
</section>

<style>
	.inline {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
	}
	.inline .field {
		flex: 1;
		min-width: 12rem;
	}
	.send {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-height: 44px;
	}
	.send input {
		width: 1.25rem;
		height: 1.25rem;
	}
</style>
