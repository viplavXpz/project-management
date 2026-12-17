<script lang="ts">
	/**
	 * Sales settings (Part 4), now in Settings (UI redesign): one section per page at
	 * `/settings/sales/<slug>`, its title the section's own name; Settings' own menu (the sidebar in settings mode, More on a phone)
	 * lists the sections. Each section is a list page (every change saves at once) or a form page
	 * (one Save bar at the foot), never both (ruling 1.2, `SAVE_MODEL`). All eight share one
	 * column (width `list`).
	 */
	import { page } from '$app/state';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';

	let { children } = $props();
	provideMutator();
	// The page is named for what it is ("WhatsApp", "Flags and warnings"); "Sales settings" is where it is.
	// One line each saying what the page controls and who it changes things for.
	const ABOUT: Record<string, string> = {
		statuses: 'The statuses a lead can have, and the six quick buttons after a call. For every rep.',
		day: 'The rules of the calling day: tries, working hours, follow-ups. For every rep.',
		team: 'Who is in the sales team, who takes leads, and each rep\'s day.',
		calling: 'The browser phone for each rep, the countries that can be called, and recordings.',
		whatsapp: 'The approved WhatsApp templates reps may send.',
		email: 'The email templates reps send, and the files that go with them, such as the Brochure PDF.',
		board: 'When the Team board flags a rep who is behind, and warns about running out of leads.',
		reasons: 'What a next action can be waiting for. Reps pick one, or type their own words.'
	};
	const slug = $derived<string>(page.data.section?.slug ?? '');
	const title = $derived(page.data.section?.label ?? 'Sales settings');
</script>

<svelte:head><title>Sales settings · Settings</title></svelte:head>

<PageHeader {title} meta={ABOUT[slug] ?? (page.data.section ? 'Sales settings' : undefined)} />
<div class="section">
	{@render children()}
</div>

<style>
	.section {
		min-width: 0;
	}
</style>
