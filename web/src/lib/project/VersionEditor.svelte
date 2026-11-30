<!--
	Adding items to a version that was never shown to the client: upload a file into an item
	(one the milestone already has, or a new one with a name of its own: clients see item names,
	never file names), upload several files at once as numbered items ("Still 01", "Still 02", …,
	P-5), add a file that was uploaded but never added ("Add an uploaded file", P-3), or carry an
	item's file over from an earlier version. Each change touches one item only
	(`PUT …/items/{slot}`), so two people adding files at once never overwrite each other.

	Every item chosen gets its own uploader, which stays while it is busy: choosing another item
	never cuts off a running upload (F-3).
-->
<script lang="ts">
	import { tick } from 'svelte';
	import { sendJson } from '$lib/api/client';
	import type { FilePurpose, SlotView, VersionStudio } from '$lib/media/types';
	import Uploader from '$lib/upload/Uploader.svelte';
	import type { SlotTarget } from '$lib/upload/client.svelte';
	import { itemNameProblem, MAX_ITEM_NAME } from '$lib/upload/plan';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import AttachUploaded from './AttachUploaded.svelte';
	import AddressesPicker from '$lib/review/AddressesPicker.svelte';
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
	const MANY = '__many__';
	let choice = $state<string>('');
	let newName = $state('');
	let base = $state('Still');
	let nameError = $state('');
	interface Target {
		key: string;
		slot: SlotTarget | null;
		name: string;
		many: boolean;
	}
	let targets = $state<Target[]>([]);
	let busy = $state<Record<string, boolean>>({});
	let carryMessage = $state('');
	let uploaders: Record<string, HTMLElement | undefined> = $state({});

	$effect(() => {
		// Default to the first free item, or a new one when the milestone has none to fill.
		if (!choice || (choice !== NEW && choice !== MANY && !free.some((s) => s.id === choice))) choice = free[0]?.id ?? NEW;
	});

	async function start(e: SubmitEvent) {
		e.preventDefault();
		nameError = '';
		let target: Target;
		if (choice === MANY) {
			const b = base.trim();
			nameError = itemNameProblem(b, false) ?? '';
			if (nameError) return;
			target = { key: 'many', slot: null, name: b, many: true };
		} else if (choice === NEW) {
			const name = newName.trim();
			nameError = itemNameProblem(name, false) ?? '';
			if (nameError) return;
			const existing = slots.find((s) => s.name.toLowerCase() === name.toLowerCase());
			if (existing && have.has(existing.id)) {
				nameError = `This version already has an item called ${existing.name}. Use Replace on it instead.`;
				return;
			}
			target = existing
				? { key: existing.id, slot: { id: existing.id }, name: existing.name, many: false }
				: { key: `new:${name.toLowerCase()}`, slot: { name }, name, many: false };
		} else {
			const slot = slots.find((s) => s.id === choice);
			if (!slot) return;
			target = { key: slot.id, slot: { id: slot.id }, name: slot.name, many: false };
		}
		// A bound prop with a default can't be bound to `undefined` (Svelte props_invalid_value).
		busy[target.key] ??= false;
		const at = targets.findIndex((t) => t.key === target.key);
		if (at >= 0) {
			// Already open: a running uploader is never replaced (F-3); the batch name may change.
			if (!busy[target.key]) targets[at] = target;
		} else {
			targets.push(target);
		}
		await tick();
		// Straight to the file chooser of the item just picked.
		uploaders[target.key]?.querySelector<HTMLElement>('.drop button, [data-testid="name-items"] input')?.focus();
	}

	async function closeTarget(t: Target) {
		if (busy[t.key]) return;
		targets = targets.filter((x) => x.key !== t.key);
		delete busy[t.key];
		await tick();
		document.getElementById(`${uid}-choose`)?.focus();
	}

	function done(t: Target) {
		// Only the name this upload used: the field may already hold the next item's name.
		if (!t.many && t.slot && 'name' in t.slot && newName.trim().toLowerCase() === t.name.toLowerCase()) newName = '';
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
				<option value={MANY}>Several new items, one per file…</option>
			</select>
		</div>
		{#if choice === NEW}
			<div class="field-row">
				<label for="{uid}-name">Name of the new item</label>
				<input
					id="{uid}-name"
					class="field"
					type="text"
					maxlength={MAX_ITEM_NAME + 1}
					autocomplete="off"
					bind:value={newName}
					aria-invalid={nameError ? 'true' : undefined}
					aria-describedby="{uid}-name-hint{nameError ? ` ${uid}-name-error` : ''}"
					data-testid="new-item-name"
				/>
				<p class="hint" id="{uid}-name-hint">The client sees this name, never the file’s name.</p>
				<FormMessage message={nameError} id="{uid}-name-error" />
			</div>
		{:else if choice === MANY}
			<div class="field-row">
				<label for="{uid}-base">Name them</label>
				<input
					id="{uid}-base"
					class="field"
					type="text"
					maxlength={MAX_ITEM_NAME + 1}
					autocomplete="off"
					bind:value={base}
					aria-invalid={nameError ? 'true' : undefined}
					aria-describedby="{uid}-base-hint{nameError ? ` ${uid}-base-error` : ''}"
					data-testid="many-items-base"
				/>
				<p class="hint" id="{uid}-base-hint">
					Each file becomes its own item, numbered after this name (“{base.trim() || 'Still'} 01”, “{base.trim() || 'Still'} 02”, …).
					You can change each name once the files are chosen. The client sees these names, never the files’ names.
				</p>
				<FormMessage message={nameError} id="{uid}-base-error" />
			</div>
		{/if}
		<button type="submit" class="btn secondary" id="{uid}-choose" data-testid="choose-item">
			{choice === MANY ? 'Upload several files' : 'Upload into this item'}
		</button>
	</form>

	{#each targets as t (t.key)}
		<div class="upload" bind:this={uploaders[t.key]} data-testid="item-uploader">
			<Uploader
				project={projectId}
				{purpose}
				versionId={version.id}
				slot={t.slot}
				level={4}
				title={t.many ? `Upload several items into ${studioTitle(version)}` : `Upload into ${t.name}`}
				names={t.many
					? { base: t.name, taken: slots.map((s) => s.name), inVersion: version.items.map((i) => i.slot_name) }
					: null}
				bind:busy={busy[t.key]}
				onuploaded={() => done(t)}
			/>
			{#if busy[t.key]}
				<p class="hint">This stays open until its uploads are done. Cancel an upload to stop it.</p>
			{:else}
				<button type="button" class="link-button" onclick={() => closeTarget(t)}>
					Close<span class="sr-only">{' '}the uploader for {t.name}</span>
				</button>
			{/if}
		</div>
	{/each}

	<AttachUploaded {projectId} {version} {slots} {purpose} />

	{#if version.kind === 'review'}
		<AddressesPicker {projectId} versionId={version.id} />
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
	.upload {
		display: grid;
		gap: var(--space-2);
	}
	.upload .link-button {
		justify-self: start;
	}
	@media (max-width: 480px) {
		.add .btn,
		.carry .btn {
			width: 100%;
		}
	}
</style>
