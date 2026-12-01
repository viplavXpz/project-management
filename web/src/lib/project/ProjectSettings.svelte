<script lang="ts">
	import { goto } from '$app/navigation';
	import { sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { fieldCopy, messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import ProjectMedia from '$lib/admin/ProjectMedia.svelte'; // Plan 8
	import type { StudioProject } from './types';

	/** Project details (name, kind of job, review rounds, who sends feedback) and archiving. */
	let {
		project,
		canEdit,
		canArchive,
		ready
	}: { project: StudioProject; canEdit: boolean; canArchive: boolean; ready: boolean } = $props();

	const mutator = useMutator();
	const waiting = $derived(mutator.busy ? 'true' : undefined);
	let open = $state(false);
	// A field nobody touched here follows what someone else saved.
	const fields = fieldCopy(() => ({
		name: project.name,
		jobType: project.job_type ?? '',
		rounds: project.round_limit as number | null,
		mode: project.feedback_send_mode
	}));
	const f = fields.draft;
	let message = $state('');
	let heading: HTMLElement | undefined = $state();
	let editToggle: HTMLButtonElement | undefined = $state();

	const roundsOk = $derived(f.rounds !== null && Number.isInteger(f.rounds) && f.rounds >= 0 && f.rounds <= 20);

	async function save(event: SubmitEvent) {
		event.preventDefault();
		if (mutator.busy) return;
		message = '';
		if (!f.name.trim()) {
			message = 'Enter a project name.';
			return;
		}
		if (!roundsOk) {
			message = 'Review rounds must be a whole number from 0 to 20.';
			return;
		}
		// Only what changed: someone else's change to another field is never sent back stale.
		const changed = fields.changed();
		const body: Record<string, unknown> = {};
		if ('name' in changed) body.name = f.name.trim();
		if ('jobType' in changed) body.job_type = f.jobType.trim();
		if ('rounds' in changed) body.round_limit = f.rounds;
		if ('mode' in changed) body.feedback_send_mode = f.mode;
		if (Object.keys(body).length === 0) {
			open = false;
			return;
		}
		const result = await mutator.run(() => sendJson(fetch, 'PATCH', `/api/projects/${project.id}`, body), {
			done: 'Project details saved.',
			// Saved: the form closes with its Save button, so focus goes to the button that opens it.
			fallback: () => editToggle ?? heading,
			onSettled: (r) => {
				if (r.status !== 'ok') return;
				fields.reset();
				open = false;
			}
		});
		message = messageOf(result);
	}

	async function archive(archived: boolean) {
		if (mutator.busy) return;
		if (archived) {
			const ok = await confirmAction({
				title: `Archive ${project.name}?`,
				body: 'It leaves the projects list (you can still open it and bring it back later). Nothing is deleted.',
				confirmLabel: 'Archive project'
			});
			if (!ok) return;
		}
		message = '';
		const confirmed = archived;
		const result = await mutator.run(
			() => sendJson(fetch, 'POST', `/api/projects/${project.id}/${archived ? 'archive' : 'unarchive'}`),
			{
				done: archived ? 'Project archived.' : 'Project restored to the list.',
				// Archived: the projects list is where the person goes next.
				invalidate: !archived,
				onOk: archived ? () => goto('/') : undefined
			}
		);
		message = messageOf(result, { confirmed });
	}
</script>

{#if canEdit || canArchive}
	<section class="card" aria-label="Project details">
		<div class="row">
			<h2 tabindex="-1" bind:this={heading}>Project details</h2>
			<div class="buttons">
				{#if canEdit}
					<button
						type="button"
						class="btn secondary small"
						bind:this={editToggle}
						aria-expanded={open}
						onclick={() => {
							// Closing without saving drops the edits; opening shows what is saved now.
							if (open) fields.reset();
							open = !open;
						}}
					>
						{open ? 'Close' : 'Edit details'}
					</button>
				{/if}
				{#if canArchive}
					<button type="button" class="btn secondary small" disabled={!ready} aria-disabled={waiting} onclick={() => archive(!project.archived)}>
						{project.archived ? 'Bring back from the archive' : 'Archive project'}
					</button>
				{/if}
			</div>
		</div>
		{#if project.archived}
			<p class="muted">This project is archived: it is hidden from the projects list.</p>
			<ProjectMedia {project} /><!-- Plan 8: Admins delete or restore an archived project's media -->
		{/if}
		{#if open}
			<form onsubmit={save} oninput={() => (message = '')} novalidate>
				<div class="fields">
					<label>Project name <input class="field" type="text" maxlength="120" bind:value={f.name} /></label>
					<label>Kind of job <input class="field" type="text" maxlength="60" bind:value={f.jobType} /></label>
					<label>Review rounds included
						<input
							class="field"
							type="number"
							min="0"
							max="20"
							step="1"
							inputmode="numeric"
							bind:value={f.rounds}
							aria-describedby="settings-rounds-help"
						/>
						<span id="settings-rounds-help" class="hint" data-testid="rounds-help">
							{f.rounds === 0
								? 'Every feedback round needs your OK: each send arrives as an extra round for a Lead to accept.'
								: 'Past this, a send arrives as an extra round for a Lead to accept or decline.'}
						</span>
					</label>
					<label>Who can send feedback
						<select class="field" bind:value={f.mode}>
							<option value="any_member">Anyone at the client (default)</option>
							<option value="client_lead_only">Only client leads</option>
						</select>
					</label>
				</div>
				<FormMessage {message} />
				<p><button class="btn" type="submit" disabled={!ready} aria-disabled={waiting}>Save details</button></p>
			</form>
		{:else}
			<FormMessage {message} />
		{/if}
	</section>
{/if}

<style>
	section {
		margin-top: var(--space-5);
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
		justify-content: space-between;
		align-items: center;
	}
	h2 {
		margin: 0;
	}
	.buttons {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.fields {
		display: grid;
		gap: var(--space-3);
		grid-template-columns: repeat(auto-fit, minmax(12rem, 1fr));
		margin-top: var(--space-4);
	}
	label {
		display: grid;
		gap: var(--space-1);
		font-size: 0.85rem;
		color: var(--text-2);
	}
</style>
