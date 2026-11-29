<script lang="ts">
	import { onMount } from 'svelte';
	import { invalidateAll } from '$app/navigation';
	import { sendJson } from '$lib/api/client';
	import { errorText } from '$lib/admin/errors';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import type { StudioProjectPerson } from './types';

	/**
	 * Studio people who can open this project because they are assigned work on it. Access ends
	 * on its own with their last assignment; Remove ends it now and takes them off their work here.
	 */
	let { projectId, people }: { projectId: string; people: StudioProjectPerson[] } = $props();

	let ready = $state(false);
	onMount(() => (ready = true));
	let busy = $state(false);
	let message = $state('');

	async function remove(person: StudioProjectPerson) {
		const ok = await confirmAction({
			title: `Remove ${person.name} from this project?`,
			body: 'They lose access to this project straight away and are taken off its milestones and tasks. Assigning them work again gives access back.',
			confirmLabel: 'Remove from project',
			cancelLabel: 'Keep them',
			danger: true
		});
		if (!ok || busy) return;
		busy = true;
		message = '';
		try {
			const res = await sendJson(fetch, 'DELETE', `/api/projects/${projectId}/studio-people/${person.user_id}`);
			if (res.ok) {
				toast(`${person.name} was removed from the project.`);
				await invalidateAll();
			} else {
				message = await errorText(res);
			}
		} finally {
			busy = false;
		}
	}
</script>

<section class="card" aria-labelledby="studio-people-h">
	<h2 id="studio-people-h">Studio people on this project</h2>
	<p class="hint">People who reach only their assigned projects. Their access ends when their last assignment here goes.</p>
	{#if people.length === 0}
		<p class="muted">Nobody is assigned work here yet.</p>
	{:else}
		<ul class="people">
			{#each people as person (person.user_id)}
				<li data-testid="studio-person">
					<strong>{person.name}</strong>
					{#if person.is_freelancer}<span class="muted small">Freelancer</span>{/if}
					<button
						type="button"
						class="btn secondary small"
						disabled={!ready || busy}
						aria-label="Remove {person.name} from the project"
						onclick={() => remove(person)}>Remove</button
					>
				</li>
			{/each}
		</ul>
	{/if}
	<FormMessage {message} />
</section>

<style>
	section {
		margin-top: var(--space-5);
	}
	.people {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-2);
	}
	.people li {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-3);
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
	}
	.people li button {
		margin-left: auto;
	}
	.hint,
	.small {
		font-size: 0.85rem;
	}
</style>
