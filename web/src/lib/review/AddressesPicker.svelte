<!--
	"This version addresses…" (D15), in the version editor: the open comments of the milestone
	made on earlier versions, the caller's assignments first. Each tick is one PUT and each untick
	one DELETE (never a whole-list save). Once the version was shared the ticks are frozen and the
	list says why; the client sees "8 of 9 changes made" from the share on.
-->
<script lang="ts">
	import { onMount } from 'svelte';
	import { api, sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import type { AddressesView } from './dialogs';

	let { projectId, versionId, readOnly = false, onview }: {
		projectId: string;
		versionId: string;
		/** Only to read: the review room (the ticks are set on the share, or on the versions page). */
		readOnly?: boolean;
		/** How many are ticked, for the room's bar. */
		onview?: (v: { made: number; total: number }) => void;
	} = $props();

	const mutator = useMutator();
	let view = $state<AddressesView | null>(null);
	let loadError = $state('');
	let message = $state('');
	const base = $derived(`/api/projects/${projectId}/versions/${versionId}/addresses`);

	async function load() {
		const res = await api(fetch, base);
		if (res.ok) {
			view = (await res.json()) as AddressesView;
			loadError = '';
			onview?.({ made: view.candidates.filter((c) => c.ticked || c.done).length, total: view.candidates.length });
		} else {
			loadError = 'The comments could not be loaded.';
		}
	}

	onMount(load);

	async function toggle(id: string, on: boolean) {
		message = '';
		const result = await mutator.run(() => sendJson(fetch, on ? 'PUT' : 'DELETE', `${base}/${id}`), {
			invalidate: false
		});
		if (result.status === 'error') message = messageOf(result);
		await load();
	}
</script>

<section class="addresses" class:room={readOnly} aria-labelledby="addresses-{versionId}" data-testid="addresses-picker">
	<h3 id="addresses-{versionId}">{readOnly ? 'What the client asked for' : 'What this version fixes'}</h3>
	{#if loadError}
		<p class="muted">{loadError}</p>
	{:else if view}
		{#if !view.editable}
			<p class="muted">
				{view.reason === 'version_frozen'
					? 'This version was shared, so this list is closed.'
					: 'This project is archived.'}
			</p>
		{/if}
		{#if view.candidates.length === 0}
			<EmptyState line="No open client comments from earlier versions." />
		{:else}
			<ul class="list">
				{#each view.candidates as c (c.comment_id)}
					<li>
						{#if readOnly}
							<p class="row">
								{c.number ? `${c.number}. ` : ''}{c.body}
								<span class:fixed={c.ticked || c.done}>{c.slot_name}. {c.ticked ? 'Fixed in this draft' : c.done ? 'Done' : 'Not made yet'}</span>
							</p>
						{:else}
						<label>
							<input
								type="checkbox"
								checked={c.ticked}
								disabled={!view.editable}
								onchange={(e) => toggle(c.comment_id, (e.currentTarget as HTMLInputElement).checked)}
							/>
							<span>
								{c.number ? `${c.number}. ` : ''}{c.body}
								{#if c.assigned_to_me}<span class="mine">, yours</span>{/if}
							</span>
						</label>
						{/if}
					</li>
				{/each}
			</ul>
		{/if}
		<FormMessage {message} />
	{/if}
</section>

<style>
	/* In the room the heading starts a group of its own: a group's gap above it, so it never reads as
	   the caption of "Add a general comment" over it (round 6, ui 11). */
	.addresses.room {
		padding: var(--space-5) var(--space-4) var(--space-3);
		border-bottom: 1px solid var(--border);
	}
	.addresses h3 {
		font: var(--t-label);
		color: var(--text-2);
		margin: 0;
	}
	.addresses p {
		margin: var(--space-2) 0 0;
	}
	.list {
		margin: var(--space-2) 0 0;
		list-style: none;
		padding: 0;
		display: grid;
		gap: 0.25rem;
	}
	.row {
		padding: var(--space-2) 0;
		border-top: 1px solid var(--border);
		color: var(--text-strong);
	}
	.row span {
		display: block;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.row .fixed {
		color: var(--success);
	}
	.list label {
		display: flex;
		gap: 0.5rem;
		align-items: flex-start;
		min-height: var(--hit);
	}
	.mine {
		font-weight: 600;
	}
</style>
