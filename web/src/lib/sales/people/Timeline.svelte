<script lang="ts">
	/** A person's timeline, newest first: notes, calls, status changes, owner changes. Your own
	 *  entries have a "…" with Edit, Change and Delete (CRM feedback, 14 Dec). */
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { MORE } from '$lib/ui/icons';
	import { sendJson } from '$lib/api/client';
	import { currentZone, formatInstant } from '$lib/format';
	import { createMutator } from '$lib/ui/mutate.svelte';
	import { deleteQuestion, editableText, entryActions } from './entry-edits';
	import { PEOPLE_MESSAGES } from './messages';
	import type { TimelineItem } from './types';
	import { entryLabel, entryLine, shortWhen } from './timeline-words';

	let { items, more, onmore, busy = false, onchanged, onchange }: {
		items: TimelineItem[];
		/** There are older entries to load. */
		more: boolean;
		onmore: () => void;
		busy?: boolean;
		/** An entry was edited or deleted: read the page again. */
		onchanged?: () => void;
		/** "Change" on your latest outcome: the page opens the outcome card for it. */
		onchange?: (i: TimelineItem) => void;
	} = $props();

	const mutator = createMutator();
	let open = $state<string | null>(null);
	let editing = $state<string | null>(null);
	let asking = $state<string | null>(null);
	let text = $state('');

	const MESSAGES = {
		...PEOPLE_MESSAGES,
		not_your_entry: 'Only the person who wrote this can change it.',
		cannot_edit: 'This can no longer be changed: something happened on this lead since.',
		real_call: 'This call really rang, so it stays. Change its outcome instead.',
		empty_note: 'Write something, or delete it instead.'
	};

	function startEdit(i: TimelineItem) {
		open = null;
		asking = null;
		editing = i.id;
		text = editableText(i);
	}

	async function saveEdit(i: TimelineItem) {
		const r = await mutator.run(() => sendJson(fetch, 'PATCH', `/api/sales/timeline/${i.id}`, { text: text.trim() }), {
			done: 'Saved',
			messages: MESSAGES,
			invalidate: false
		});
		if (r.status === 'ok') {
			editing = null;
			onchanged?.();
		}
	}

	async function remove(i: TimelineItem) {
		const r = await mutator.run(() => sendJson(fetch, 'DELETE', `/api/sales/timeline/${i.id}`), {
			done: i.kind === 'note' ? 'Note deleted' : 'Outcome deleted',
			messages: MESSAGES,
			invalidate: false
		});
		asking = null;
		if (r.status === 'ok') onchanged?.();
	}
</script>

{#if items.length === 0}
	<EmptyState testid="timeline-empty" line="Nothing yet. Add a note after your next call." />
{:else}
	<ol class="timeline" data-testid="timeline">
		{#each items as i (i.id)}
			{@const can = entryActions(i)}
			<li class="entry" data-kind={i.kind} data-testid="timeline-entry">
				<span class="when num" title={formatInstant(i.at)}>{shortWhen(i.at, currentZone())}</span>
				<span class="kind">{entryLabel(i.kind)}</span>
				{#if editing === i.id}
					<span class="text edit">
						<textarea class="input" rows="2" maxlength="4000" bind:value={text} aria-label="Edit the note" data-testid="entry-edit-text"></textarea>
						<span class="row">
							<button type="button" class="btn small" aria-disabled={mutator.busy ? 'true' : undefined} onclick={() => saveEdit(i)} data-testid="entry-edit-save">Save</button>
							<button type="button" class="btn quiet small" onclick={() => (editing = null)}>Cancel</button>
						</span>
					</span>
				{:else}
					<span class="text">{entryLine(i)}{#if i.edited}<span class="edited"> (edited)</span>{/if}</span>
				{/if}
				<span class="who">
					{#if i.actor_name}{i.actor_name}{/if}
					{#if (can.editText || can.change || can.delete) && editing !== i.id}
						<button
							type="button"
							class="btn icon more"
							aria-label="More for this entry"
							aria-expanded={open === i.id}
							onclick={() => (open = open === i.id ? null : i.id)}
							data-testid="entry-more"><Icon path={MORE} /></button
						>
					{/if}
				</span>
				{#if open === i.id}
					<span class="actions" role="group" aria-label="This entry">
						{#if can.editText}<button type="button" class="btn quiet small" onclick={() => startEdit(i)} data-testid="entry-edit">{i.kind === 'note' ? 'Edit' : 'Edit note'}</button>{/if}
						{#if can.change}<button type="button" class="btn quiet small" onclick={() => { open = null; onchange?.(i); }} data-testid="entry-change">Change</button>{/if}
						{#if can.delete}<button type="button" class="btn quiet small danger" onclick={() => { open = null; asking = i.id; }} data-testid="entry-delete">Delete</button>{/if}
					</span>
				{/if}
				{#if asking === i.id}
					<span class="actions ask" role="alertdialog" aria-label={deleteQuestion(i)}>
						<span>{deleteQuestion(i)}</span>
						<button type="button" class="btn small danger" aria-disabled={mutator.busy ? 'true' : undefined} onclick={() => remove(i)} data-testid="entry-delete-yes">Delete</button>
						<button type="button" class="btn quiet small" onclick={() => (asking = null)}>Cancel</button>
					</span>
				{/if}
			</li>
		{/each}
	</ol>
	{#if more}
		<button type="button" class="btn quiet" aria-disabled={busy} onclick={onmore}>Show older</button>
	{/if}
{/if}

<style>
	.edited {
		color: var(--text-2);
		font: var(--t-label);
	}
	.edit {
		display: grid;
		gap: var(--space-2);
	}
	.row,
	.actions {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.actions {
		grid-column: 1 / -1;
	}
	.ask span {
		color: var(--text-strong);
	}
	.more {
		margin-left: var(--space-1);
	}
	.timeline {
		list-style: none;
		margin: 0 0 var(--space-4);
		padding: 0;
	}
	.entry {
		display: grid;
		grid-template-columns: 9rem 5.5rem minmax(0, 1fr) auto;
		gap: var(--space-3);
		padding: var(--space-3) 0;
		border-bottom: 1px solid var(--border);
	}
	.when,
	.kind,
	.who {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.text {
		min-width: 0;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
		color: var(--text-strong);
	}
	@media (max-width: 767px) {
		.entry {
			grid-template-columns: minmax(0, 1fr) auto;
			grid-template-areas: 'when kind' 'text text' 'who who';
		}
		.when {
			grid-area: when;
		}
		.kind {
			grid-area: kind;
			text-align: end;
		}
		.text {
			grid-area: text;
		}
		.who {
			grid-area: who;
		}
	}
</style>
