<script lang="ts">
	import { untrack } from 'svelte';
	import { goto, invalidateAll } from '$app/navigation';
	import { sendJson } from '$lib/api/client';
	import { errorText } from '$lib/admin/errors';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import type { StudioProject } from './types';

	/** Project details (name, kind of job, review cycles, who sends feedback) and archiving. */
	let {
		project,
		canEdit,
		canArchive,
		ready
	}: { project: StudioProject; canEdit: boolean; canArchive: boolean; ready: boolean } = $props();

	let open = $state(false);
	let name = $state(untrack(() => project.name));
	let jobType = $state(untrack(() => project.job_type ?? ''));
	let rounds = $state<number | null>(untrack(() => project.round_limit));
	let mode = $state(untrack(() => project.feedback_send_mode));
	let message = $state('');
	let busy = $state(false);

	const roundsOk = $derived(rounds !== null && Number.isInteger(rounds) && rounds >= 0 && rounds <= 20);

	async function save(event: SubmitEvent) {
		event.preventDefault();
		if (busy) return;
		message = '';
		if (!name.trim()) {
			message = 'Enter a project name.';
			return;
		}
		if (!roundsOk) {
			message = 'Review cycles must be a whole number from 0 to 20.';
			return;
		}
		busy = true;
		const res = await sendJson(fetch, 'PATCH', `/api/projects/${project.id}`, {
			name: name.trim(),
			job_type: jobType.trim(),
			round_limit: rounds,
			feedback_send_mode: mode
		});
		busy = false;
		if (res.ok) {
			toast('Project details saved.');
			open = false;
			await invalidateAll();
		} else {
			message = await errorText(res);
		}
	}

	async function archive(archived: boolean) {
		if (archived) {
			const ok = await confirmAction({
				title: `Archive ${project.name}?`,
				body: 'It leaves the projects list (you can still open it and bring it back later). Nothing is deleted.',
				confirmLabel: 'Archive project'
			});
			if (!ok) return;
		}
		busy = true;
		const res = await sendJson(fetch, 'POST', `/api/projects/${project.id}/${archived ? 'archive' : 'unarchive'}`);
		busy = false;
		if (res.ok) {
			toast(archived ? 'Project archived.' : 'Project restored to the list.');
			if (archived) await goto('/');
			else await invalidateAll();
		} else {
			message = await errorText(res);
		}
	}
</script>

{#if canEdit || canArchive}
	<section class="card" aria-label="Project details">
		<div class="row">
			<h2>Project details</h2>
			<div class="buttons">
				{#if canEdit}
					<button type="button" class="btn secondary small" aria-expanded={open} onclick={() => (open = !open)}>
						{open ? 'Close' : 'Edit details'}
					</button>
				{/if}
				{#if canArchive}
					<button type="button" class="btn secondary small" disabled={!ready || busy} onclick={() => archive(!project.archived)}>
						{project.archived ? 'Bring back from the archive' : 'Archive project'}
					</button>
				{/if}
			</div>
		</div>
		{#if project.archived}
			<p class="muted">This project is archived: it is hidden from the projects list.</p>
		{/if}
		{#if open}
			<form onsubmit={save} oninput={() => (message = '')} novalidate>
				<div class="fields">
					<label>Project name <input class="field" type="text" maxlength="120" bind:value={name} /></label>
					<label>Kind of job <input class="field" type="text" maxlength="60" bind:value={jobType} /></label>
					<label>Review cycles included
						<input class="field" type="number" min="0" max="20" step="1" inputmode="numeric" bind:value={rounds} />
					</label>
					<label>Who can send feedback
						<select class="field" bind:value={mode}>
							<option value="any_member">Anyone from the client side</option>
							<option value="client_lead_only">Only a client lead</option>
						</select>
					</label>
				</div>
				<FormMessage {message} />
				<p><button class="btn" type="submit" disabled={!ready || busy}>Save details</button></p>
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
