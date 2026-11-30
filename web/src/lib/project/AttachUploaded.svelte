<!--
	"Add an uploaded file" (P-3, QA3-3): the caller's own uploaded files of this purpose that no
	version holds (an upload whose adding to its version failed, or one finished in another
	browser), each put into an item of this version without uploading it again. One item at a
	time (`PUT …/items/{slot}`), so nobody else's change is overwritten.
-->
<script lang="ts">
	import { api, postJson, sendJson } from '$lib/api/client';
	import { formatInstant } from '$lib/format';
	import { formatBytes } from '$lib/media/format';
	import type { FilePurpose, SlotView, VersionStudio } from '$lib/media/types';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { itemNameProblem, MAX_ITEM_NAME } from '$lib/upload/plan';
	import { kindLabel } from './files';
	import { studioTitle } from './versions';

	/**
	 * One entry of `GET /api/projects/{id}/files/unattached?purpose=` (fix contract 4). NOTE: the
	 * generated contract does not have this shape yet; switch to the schema type once
	 * `npm run gen:api` runs after the merge.
	 */
	interface UnattachedFile {
		file_id: string;
		uploaded_at: string;
		size_bytes: number;
		media_kind: string;
		status: string;
	}

	let {
		projectId,
		version,
		slots,
		purpose
	}: {
		projectId: string;
		version: VersionStudio;
		slots: SlotView[];
		purpose: FilePurpose;
	} = $props();

	const mutator = useMutator();
	const waiting = $derived(mutator.busy ? 'true' : undefined);
	const uid = $derived(`attach-${version.id}`);
	const have = $derived(new Set(version.items.map((i) => i.slot_id)));
	const free = $derived(slots.filter((s) => !have.has(s.id)));
	const NEW = '__new__';

	let open = $state(false);
	let loading = $state(false);
	let files = $state<UnattachedFile[] | null>(null);
	let loadProblem = $state('');
	let picked = $state('');
	let choice = $state('');
	let newName = $state('');
	let message = $state('');
	let nameError = $state('');

	async function load() {
		loading = true;
		loadProblem = '';
		try {
			const res = await api(fetch, `/api/projects/${encodeURIComponent(projectId)}/files/unattached?purpose=${purpose}`);
			if (!res.ok) {
				loadProblem = 'The uploaded files could not be listed. Try again in a moment.';
				files = [];
			} else {
				files = ((await res.json()) as UnattachedFile[]).filter((f) => ['uploaded', 'processing', 'ready'].includes(f.status));
				picked = files[0]?.file_id ?? '';
			}
		} catch {
			loadProblem = 'We could not reach the server. Check your connection and try again.';
			files = [];
		} finally {
			loading = false;
		}
	}

	async function toggle() {
		open = !open;
		message = '';
		if (open) {
			choice = free[0]?.id ?? NEW;
			await load();
		}
	}

	function statusWord(s: string): string {
		return s === 'ready' ? 'ready' : 'being prepared';
	}

	async function attach(e: SubmitEvent) {
		e.preventDefault();
		message = '';
		nameError = '';
		const file = files?.find((f) => f.file_id === picked);
		if (!file) {
			message = 'Choose a file first.';
			return;
		}
		const base = `/api/projects/${encodeURIComponent(projectId)}`;
		let slotId = choice;
		let label = free.find((s) => s.id === choice)?.name ?? '';
		if (choice === NEW) {
			const name = newName.trim();
			nameError = itemNameProblem(name, false) ?? '';
			const existing = slots.find((s) => s.name.toLowerCase() === name.toLowerCase());
			if (!nameError && existing && have.has(existing.id)) {
				nameError = `This version already has an item called ${existing.name}. Use Replace on it instead.`;
			}
			if (nameError) return;
			label = existing?.name ?? name;
			slotId = existing?.id ?? '';
		}
		const result = await mutator.run(
			async () => {
				let sid = slotId;
				if (!sid) {
					// A new item first, then the file into it.
					const created = await postJson(fetch, `${base}/milestones/${encodeURIComponent(version.milestone_id)}/slots`, {
						name: label
					});
					if (!created.ok) return created;
					sid = ((await created.json()) as { id: string }).id;
				}
				return sendJson(fetch, 'PUT', `${base}/versions/${encodeURIComponent(version.id)}/items/${encodeURIComponent(sid)}`, {
					file_id: file.file_id
				});
			},
			{
				done: `The file is now ${label} in ${studioTitle(version)}.`,
				onSettled: (r) => {
					if (r.status === 'ok') {
						open = false;
						newName = '';
					}
				}
			}
		);
		message = messageOf(result);
	}
</script>

<div class="attach">
	<button type="button" class="btn secondary" aria-expanded={open ? 'true' : 'false'} aria-controls="{uid}-panel" onclick={toggle} data-testid="attach-uploaded">
		{open ? 'Close' : 'Add an uploaded file'}<span class="sr-only">{' '}to {studioTitle(version)}</span>
	</button>
	<FormMessage {message} />
	{#if open}
		<div id="{uid}-panel" class="panel" data-testid="attach-panel">
			{#if loading}
				<p class="muted" role="status">Looking for your uploaded files…</p>
			{:else if loadProblem}
				<p class="error-text" role="alert">{loadProblem}</p>
			{:else if files && files.length === 0}
				<p class="muted" data-testid="no-unattached">
					You have no uploaded files waiting to be added. Files you upload into an item are added to it on their own.
				</p>
			{:else if files}
				<form class="form" onsubmit={attach} novalidate>
					<fieldset>
						<legend>Your uploaded files that no version holds</legend>
						{#each files as f (f.file_id)}
							<label class="choice">
								<input type="radio" name="{uid}-file" value={f.file_id} bind:group={picked} />
								<span>{kindLabel(f.media_kind)} · {formatBytes(f.size_bytes)} · uploaded {formatInstant(f.uploaded_at)} · {statusWord(f.status)}</span>
							</label>
						{/each}
					</fieldset>
					<div class="field-row">
						<label for="{uid}-slot">Into the item</label>
						<select id="{uid}-slot" class="field" bind:value={choice}>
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
								maxlength={MAX_ITEM_NAME + 1}
								autocomplete="off"
								bind:value={newName}
								aria-invalid={nameError ? 'true' : undefined}
								aria-describedby="{uid}-name-hint{nameError ? ` ${uid}-name-error` : ''}"
							/>
							<p class="hint" id="{uid}-name-hint">The client sees this name, never the file’s name.</p>
							<FormMessage message={nameError} id="{uid}-name-error" />
						</div>
					{/if}
					<button type="submit" class="btn" aria-disabled={waiting}>Add to {studioTitle(version)}</button>
				</form>
			{/if}
		</div>
	{/if}
</div>

<style>
	.attach {
		display: grid;
		gap: var(--space-3);
	}
	.attach > .btn {
		justify-self: start;
	}
	.panel,
	.form {
		display: grid;
		gap: var(--space-3);
		max-width: 36rem;
	}
	fieldset {
		margin: 0;
		padding: var(--space-3);
		border: 1px solid var(--border);
		border-radius: var(--radius-input);
		display: grid;
		gap: var(--space-2);
	}
	legend {
		padding: 0 var(--space-1);
	}
	.choice {
		display: flex;
		gap: var(--space-2);
		align-items: center;
		min-height: 44px;
	}
	.choice input {
		width: 20px;
		height: 20px;
		flex: none;
	}
	.field-row {
		display: grid;
		gap: var(--space-1);
	}
	.form .btn {
		justify-self: start;
	}
	@media (max-width: 480px) {
		.attach > .btn,
		.form .btn {
			width: 100%;
		}
	}
</style>
