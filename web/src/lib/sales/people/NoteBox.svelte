<script lang="ts">
	/** Add a note to the person's timeline. Saves, then clears; the page reloads its data. */
	import { sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { useMutator } from '$lib/ui/mutate.svelte';
	import { PEOPLE_MESSAGES } from './messages';

	let { personId }: { personId: string } = $props();
	const mutator = useMutator();
	let text = $state('');
	let error = $state('');

	async function add(e: SubmitEvent) {
		e.preventDefault();
		error = '';
		const body = text.trim();
		if (!body) {
			error = PEOPLE_MESSAGES.empty_note;
			return;
		}
		const r = await mutator.run(() => sendJson(fetch, 'POST', `/api/sales/people/${personId}/notes`, { text: body }), {
			done: 'Note added',
			messages: PEOPLE_MESSAGES,
			onOk: () => {
				text = '';
			}
		});
		if (r.status === 'error') error = r.message;
	}
</script>

<form class="note" onsubmit={add}>
	<label for="note-text" class="label">Add a note</label>
	<textarea id="note-text" class="input" rows="3" bind:value={text} maxlength="4000" data-testid="note-text"></textarea>
	{#if error}<FormMessage message={error} />{/if}
	<div class="actions">
		<button type="submit" class="btn quiet" aria-disabled={mutator.busy} data-testid="note-add">Add note</button>
	</div>
</form>

<style>
	.note {
		display: grid;
		gap: var(--space-2);
		margin-bottom: var(--space-6);
		max-width: 44rem;
	}
	.label {
		font: var(--t-label);
		color: var(--text-strong);
	}
	textarea {
		width: 100%;
		resize: vertical;
	}
	.actions {
		display: flex;
		justify-content: flex-end;
	}
</style>
