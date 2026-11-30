<!--
	Adding items to a version that was never shown to the client: upload a file into an item
	(one the milestone already has, or a new one with a name of its own: clients see item names,
	never file names), or carry an item's file over from an earlier version without uploading it
	again. Each change touches one item only (`PUT …/items/{slot}`), so two people adding files
	at once never overwrite each other.
-->
<script lang="ts">
	import { tick } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import type { FilePurpose, SlotView, VersionStudio } from '$lib/media/types';
	import Uploader from '$lib/upload/Uploader.svelte';
	import type { SlotTarget } from '$lib/upload/client.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { carryCandidates, studioTitle, type CarryCandidate } from './versions';

	let {
		projectId,
		version,
		siblings,
		slots
	}: {
		projectId: string;
		version: VersionStudio;
		/** Every version of the same milestone the caller sees (for carrying items over). */
		siblings: VersionStudio[];
		/** The milestone's items (slots). */
		slots: SlotView[];
	} = $props();

	const mutator = useMutator();
	const waiting = $derived(mutator.busy ? 'true' : undefined);
	const uid = $derived(`edit-${version.id}`);
	const purpose: FilePurpose = $derived(version.kind === 'final' ? 'final' : 'review');

	const have = $derived(new Set(version.items.map((i) => i.slot_id)));
	/** Items of the milestone this version does not hold yet. */
	const free = $derived(slots.filter((s) => !have.has(s.id)));
	const carry = $derived(carryCandidates(version, siblings));

	const NEW = '__new__';
	let choice = $state<string>('');
	let newName = $state('');
	let nameError = $state('');
	let target = $state<{ slot: SlotTarget; name: string; key: string } | null>(null);
	let carryMessage = $state('');
	let uploaderBox: HTMLElement | undefined = $state();

	$effect(() => {
		// Default to the first free item, or a new one when the milestone has none to fill.
		if (!choice || (choice !== NEW && !free.some((s) => s.id === choice))) choice = free[0]?.id ?? NEW;
	});

	async function start(e: SubmitEvent) {
		e.preventDefault();
		nameError = '';
		if (choice === NEW) {
			const name = newName.trim();
			if (!name || name.length > 80 || /[\u0000-\u001f\u007f]/.test(name)) {
				nameError = 'Enter an item name of up to 80 characters, on one line (for example “Hero 16:9”).';
				return;
			}
			const existing = slots.find((s) => s.name.toLowerCase() === name.toLowerCase());
			if (existing && have.has(existing.id)) {
				nameError = `This version already has an item called ${existing.name}. Use Replace on it instead.`;
				return;
			}
			target = existing
				? { slot: { id: existing.id }, name: existing.name, key: existing.id }
				: { slot: { name }, name, key: `new:${name}` };
		} else {
			const slot = slots.find((s) => s.id === choice);
			if (!slot) return;
			target = { slot: { id: slot.id }, name: slot.name, key: slot.id };
		}
		await tick();
		// Straight to the file chooser of the item just picked.
		uploaderBox?.querySelector<HTMLElement>('button')?.focus();
	}

	function done() {
		newName = '';
	}

	async function carryOver(c: CarryCandidate) {
		carryMessage = '';
		const result = await mutator.run(
			() =>
				sendJson(fetch, 'PUT', `/api/projects/${projectId}/versions/${version.id}/items/${c.slotId}`, {
					carry_from_version_id: c.fromVersionId
				}),
			{ done: `${c.slotName} carried over from ${c.fromTitle} into ${studioTitle(version)}.` }
		);
		carryMessage = messageOf(result);
	}
</script>

<section class="editor" aria-labelledby="{uid}-title" data-testid="version-editor">
	<h4 id="{uid}-title">Add to {studioTitle(version)}</h4>

	{#if carry.length > 0}
		<div class="carry">
			<p class="muted">Keep an item from an earlier version without uploading it again:</p>
			<ul>
				{#each carry as c (c.slotId)}
					<li>
						<button type="button" class="btn secondary small" aria-disabled={waiting} onclick={() => carryOver(c)} data-testid="carry-over">
							Carry over {c.slotName} from {c.fromTitle}
						</button>
					</li>
				{/each}
			</ul>
			<FormMessage message={carryMessage} />
		</div>
	{/if}

	<form class="add" onsubmit={start} novalidate>
		<div class="field-row">
			<label for="{uid}-slot">Item</label>
			<select id="{uid}-slot" class="field" bind:value={choice} data-testid="item-choice">
				{#each free as s (s.id)}
					<option value={s.id}>{s.name}</option>
				{/each}
				<option value={NEW}>A new item…</option>
			</select>
		</div>
		{#if choice === NEW}
			<div class="field-row">
				<label for="{uid}-name">Name of the new item</label>
				<input
					id="{uid}-name"
					class="field"
					type="text"
					maxlength="80"
					autocomplete="off"
					bind:value={newName}
					aria-invalid={nameError ? 'true' : undefined}
					aria-describedby="{uid}-name-hint{nameError ? ` ${uid}-name-error` : ''}"
					data-testid="new-item-name"
				/>
				<p class="hint" id="{uid}-name-hint">The client sees this name, never the file’s name.</p>
				<FormMessage message={nameError} id="{uid}-name-error" />
			</div>
		{/if}
		<button type="submit" class="btn secondary" data-testid="choose-item">Upload into this item</button>
	</form>

	{#if target}
		<div class="upload" bind:this={uploaderBox}>
			{#key target.key}
				<Uploader
					project={projectId}
					{purpose}
					versionId={version.id}
					slot={target.slot}
					level={4}
					title={`Upload into ${target.name}`}
					onuploaded={done}
				/>
			{/key}
		</div>
	{/if}
</section>

<style>
	.editor {
		display: grid;
		gap: var(--space-3);
		padding-top: var(--space-3);
		border-top: 1px solid var(--border);
	}
	h4 {
		margin: 0;
		color: var(--text-strong);
	}
	h4:focus {
		outline: none;
	}
	.carry ul {
		margin: var(--space-2) 0 0;
		padding: 0;
		list-style: none;
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.carry p {
		margin: 0;
	}
	.add {
		display: grid;
		gap: var(--space-3);
		max-width: 32rem;
	}
	.field-row {
		display: grid;
		gap: var(--space-1);
	}
	.add .btn {
		justify-self: start;
	}
	@media (max-width: 480px) {
		.add .btn,
		.carry .btn {
			width: 100%;
		}
	}
</style>
