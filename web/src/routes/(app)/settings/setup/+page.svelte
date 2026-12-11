<script lang="ts">
	/**
	 * Settings > System > Setup (spec Part 3): the checklist in full, "1 of 3 done", and the
	 * sidebar's block: "Hide from the sidebar" in "…", then "Show in the sidebar" (kept per person
	 * in this browser). The block takes this page's answer, so the two agree. A preview reads it and
	 * changes nothing.
	 */
	import { onMount, tick } from 'svelte';
	import Checklist from '$lib/setup/Checklist.svelte';
	import { progress } from '$lib/setup/setup';
	import { setup } from '$lib/setup/store.svelte';
	import { settingsPlace } from '$lib/shell/items';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import type { MenuEntry } from '$lib/ui/types';

	let { data } = $props();

	$effect(() => setup.give(data.items));

	// Whether it is hidden is known in the browser only: no control until then.
	let mounted = $state(false);
	onMount(() => (mounted = true));
	const counted = $derived(progress(data.items));
	const offers = $derived(mounted && !data.readOnly && data.items.length > 0);
	// The menu stays (its button keeps the focus); while hidden, "Show in the sidebar" is also a
	// button in sight, the way back.
	const menu = $derived<MenuEntry[]>(
		offers
			? [setup.hidden ? { label: 'Show in the sidebar', onselect: () => setup.setHidden(false) } : { label: 'Hide from the sidebar', onselect: () => setup.setHidden(true) }]
			: []
	);
	async function show() {
		setup.setHidden(false);
		await tick();
		// The button is gone: the focus goes to "…", beside where it stood.
		document.querySelector<HTMLElement>('main [aria-label="More for Setup"]')?.focus();
	}
</script>

<svelte:head>
	<title>Setup · Settings · Xperienz</title>
</svelte:head>

<PageHeader title="Setup" meta={data.items.length ? `${counted.done} of ${counted.total} done` : undefined} {menu}>
	{#snippet side()}
		{#if offers && setup.hidden}
			<button type="button" class="btn quiet" onclick={show}>Show in the sidebar</button>
		{/if}
	{/snippet}
</PageHeader>

{#if data.items.length}
	<Checklist items={data.items} reachable={settingsPlace(data.me)} />
{:else}
	<EmptyState line="Nothing to set up." testid="setup-empty" />
{/if}
