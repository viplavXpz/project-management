<script lang="ts">
	import { sendJson } from '$lib/api/client';
	import type { components } from '$lib/api/schema';
	import { formatDay } from '$lib/format';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { anonymousName } from './person-data';

	/**
	 * Erase a person's data (Plan 8 H5, D12): anonymise. The Admin types the person's name, says
	 * why, and ticks the agreement notes to remove (none ticked by default: the Admin decides).
	 */
	type Person = components['schemas']['PersonPrivacyView'];

	let { open = $bindable(false), person, identity }: { open?: boolean; person: Person; identity?: string } = $props();

	const mutator = useMutator();
	let typed = $state('');
	let reason = $state('');
	let chosen: Record<string, boolean> = $state({});
	let message = $state('');

	const candidates = $derived(person.notes.filter((n) => !n.redacted));
	const matches = $derived(typed.trim() === person.display_name.trim());
	const reasonOk = $derived(reason.trim().length > 0 && reason.trim().length <= 300);

	async function erase(event: SubmitEvent) {
		event.preventDefault();
		if (!matches || !reasonOk || mutator.busy) return;
		message = '';
		const redact_notes = candidates.filter((n) => chosen[n.id]).map((n) => n.id);
		const result = await mutator.run(
			() =>
				sendJson(fetch, 'POST', `/api/admin/people/${person.id}/erase`, {
					confirm_name: typed.trim(),
					reason: reason.trim(),
					redact_notes
				}),
			{
				done: `Their data was erased. They now show as ${anonymousName(person.side)}.`,
				onSettled: (r) => {
					if (r.status === 'ok') {
						open = false;
						typed = '';
						reason = '';
						chosen = {};
					}
				}
			}
		);
		message = messageOf(result, { confirmed: true });
	}
</script>

<Dialog bind:open title="Erase {person.display_name}'s data?" size="lg" dismissible={!mutator.busy} class="erase-dialog">
	<form onsubmit={erase} novalidate>
		<p data-testid="erase-explainer">
			Their name and contact details are removed. Their comments and decisions stay, shown as
			{anonymousName(person.side)}. Backups keep the old details for about 65 days.
		</p>
		<p data-testid="erase-who"><strong>{identity ?? person.display_name}</strong></p>
		<p class="muted">They are signed out at once and can never sign in with this account again.</p>

		{#if candidates.length > 0}
			<fieldset>
				<legend>Agreement notes to remove</legend>
				<p class="muted">
					Tick only the notes that hold their personal details. A removed note reads "Removed at the
					person's request"; the decision it explains stays.
				</p>
				<ul>
					{#each candidates as n (n.id)}
						<li>
							<label>
								<input type="checkbox" bind:checked={chosen[n.id]} data-testid="redact-note" />
								<span>
									<strong>{n.project_code}</strong> · agreed {formatDay(n.agreed_on)}
									{#if n.mentions}<span class="tag">Mentions them</span>{/if}
									<span class="note">{n.note}</span>
								</span>
							</label>
						</li>
					{/each}
				</ul>
			</fieldset>
		{/if}

		<label class="field-row">
			Why (kept after the erasure: leave their name and contact details out)
			<textarea class="input" rows="2" maxlength="300" bind:value={reason} data-testid="erase-reason"></textarea>
		</label>
		<label class="field-row">
			Type their name, <strong>{person.display_name}</strong>, to confirm
			<input class="input" type="text" autocomplete="off" bind:value={typed} data-testid="erase-confirm-name" />
		</label>
		<FormMessage {message} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (open = false)}>Keep their data</button>
			<button type="submit" class="btn danger" disabled={!matches || !reasonOk} aria-disabled={mutator.busy ? 'true' : undefined}>
				Erase their data
			</button>
		</div>
	</form>
</Dialog>

<style>
	fieldset {
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
		padding: var(--space-3);
		margin: var(--space-3) 0;
	}
	ul {
		list-style: none;
		padding: 0;
		margin: 0;
		display: grid;
		gap: var(--space-2);
		max-height: 16rem;
		overflow-y: auto;
	}
	li label {
		display: flex;
		gap: var(--space-2);
		align-items: flex-start;
	}
	.note {
		display: block;
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
	.tag {
		font-size: 13px;
		color: var(--warning);
		margin-left: var(--space-1);
	}
	.field-row {
		display: grid;
		gap: var(--space-1);
		margin-top: var(--space-3);
	}
</style>
