<script lang="ts">
	import { sendJson } from '$lib/api/client';
	import type { components } from '$lib/api/schema';
	import { formatDay } from '$lib/format';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { redactNoteHref } from './person-data';

	/**
	 * Remove one agreement note on its own (gate C-12): a person's request without an erasure, or
	 * a note found after their erasure. The Admin says why; the note then reads "Removed at the
	 * person's request on …" everywhere, and a restore from backup removes it again.
	 */
	type Note = components['schemas']['PrivacyNoteView'];

	let {
		open = $bindable(false),
		personId,
		note
	}: { open?: boolean; personId: string; note: Note | null } = $props();

	const mutator = useMutator();
	let reason = $state('');
	let message = $state('');
	// Pressable at once; a missing reason is said under the field (UI audit 23 Dec, no. 76).
	let reasonError = $state<string | null>(null);
	const reasonOk = $derived(reason.trim().length > 0 && reason.trim().length <= 300);

	async function remove(event: SubmitEvent) {
		event.preventDefault();
		if (!note || mutator.busy) return;
		reasonError = reasonOk ? null : 'Write why, in 300 characters at most.';
		if (reasonError) return;
		message = '';
		const result = await mutator.run(
			() => sendJson(fetch, 'POST', redactNoteHref(personId, note.id), { reason: reason.trim() }),
			{
				done: 'The note was removed. It now reads "Removed at the person\'s request".',
				onSettled: (r) => {
					if (r.status === 'ok') {
						open = false;
						reason = '';
					}
				}
			}
		);
		message = messageOf(result, { confirmed: true });
	}
</script>

<Dialog bind:open title="Remove this note?" size="sm" dismissible={!mutator.busy}>
	{#if note}
		<form onsubmit={remove} novalidate>
			<p>
				<strong>{note.project_code}</strong> · agreed {formatDay(note.agreed_on)}
			</p>
			<blockquote class="note">{note.note}</blockquote>
			<p class="muted">
				The decision it explains stays. Everyone then reads "Removed at the person's request" instead
				of the note, in the history, the audit log and new exports.
			</p>
			<div class="fields">
				<Field label="Why" hint="Kept in the privacy log: leave out names and contact details." error={reasonError}>
					{#snippet children(a)}<textarea class="input" rows="2" maxlength="300" bind:value={reason} oninput={() => (reasonError = null)} {...a.input} data-testid="redact-reason"></textarea>{/snippet}
				</Field>
			</div>
			<FormMessage {message} />
			<div class="ui-dialog__actions">
				<button type="button" class="btn quiet" onclick={() => (open = false)}>Keep the note</button>
				<button type="submit" class="btn danger" aria-disabled={mutator.busy ? 'true' : undefined}>
					Remove note
				</button>
			</div>
		</form>
	{/if}
</Dialog>

<style>
	.note {
		margin: var(--space-2) 0;
		color: var(--text-2);
		overflow-wrap: anywhere;
		white-space: pre-line;
	}
	.fields {
		margin-top: var(--space-3);
	}
</style>
