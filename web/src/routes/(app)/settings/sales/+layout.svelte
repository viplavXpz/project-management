<script lang="ts">
	/**
	 * Sales settings (Part 4), now in Settings (UI redesign): one section per page at
	 * `/settings/sales/<slug>`, its title the section's own name; Settings' own menu (the sidebar in settings mode, More on a phone)
	 * lists the sections. Each section saves with its own Save at the foot, or as you make the change (the
	 * line under the title says so). All eight share one column (width `list`).
	 */
	import { page } from '$app/state';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';
	import { SAVES_AT_ONCE } from '$lib/sales/settings/sections';

	let { children } = $props();
	provideMutator();
	// The page is named for what it is ("WhatsApp", "Team board"); "Sales settings" is where it is.
	// One line each saying what the page controls and who it changes things for.
	const ABOUT: Record<string, string> = {
		statuses: 'The statuses a lead can have, and the six quick buttons after a call. For every rep.',
		day: 'The rules of each rep\'s calling day: tries, working hours, follow-ups. For every rep.',
		team: 'Who is in the sales team and who takes leads.',
		calling: 'The browser phone for each rep, the countries that can be called, and recordings.',
		whatsapp: 'The approved WhatsApp templates reps may send.',
		email: 'The email templates reps send, such as the brochure.',
		board: 'When the Team page flags a rep who is behind. Changes what the sales lead sees.',
		reasons: 'The reasons offered when a lead is closed, and what a next action can be waiting for.'
	};
	const slug = $derived<string>(page.data.section?.slug ?? '');
	const title = $derived(page.data.section?.label ?? 'Sales settings');
</script>

<svelte:head><title>Sales settings · Settings</title></svelte:head>

<PageHeader {title} meta={ABOUT[slug] ?? (page.data.section ? 'Sales settings' : undefined)} />
<div class="section">
	{#if SAVES_AT_ONCE.has(slug)}<p class="saves" data-testid="saves-at-once">Changes here are saved as you make them.</p>{/if}
	{@render children()}
</div>

<style>
	.section {
		min-width: 0;
	}
	.saves {
		margin: calc(var(--space-2) * -1) 0 var(--space-4);
		color: var(--text-2);
	}
</style>
