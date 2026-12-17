<script lang="ts">
	/**
	 * Settings > System > Setup (spec Part 3): the checklist in full, "1 of 3 done", and the
	 * sidebar's block: "Hide from the sidebar" in "…", then "Show in the sidebar" (kept per person
	 * in this browser). The block takes this page's answer, so the two agree. A preview reads it and
	 * changes nothing.
	 */
	import { onMount } from 'svelte';
	import Checklist from '$lib/setup/Checklist.svelte';
	import { setup } from '$lib/setup/store.svelte';
	import { settingsPlace } from '$lib/shell/items';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';

	let { data } = $props();

	$effect(() => setup.give(data.items));

	// Whether it is hidden is known in the browser only: no control until then.
	let mounted = $state(false);
	onMount(() => (mounted = true));
	// UX 10.10: one count, the same as the "Done (N)" fold below (it was "1 of 3 done by you" beside "Done (3)").
	const doneAll = $derived(data.items.filter((i) => i.done).length);
	const offers = $derived(mounted && !data.readOnly && data.items.length > 0);
	const admin = $derived(data.me.studio_caps.includes('settings.manage'));
</script>

<svelte:head>
	<title>Setup · Settings · Xperienz</title>
</svelte:head>

<PageHeader
	title="Setup"
	meta={data.items.length ? `${doneAll} of ${data.items.length} done` : undefined}
>
	{#snippet side()}
		{#if offers}
			<!-- One plain button, named for what it does to the sidebar (not an unlabelled "…"). -->
			<button type="button" class="btn quiet" onclick={() => setup.setHidden(!setup.hidden)} data-testid="setup-hide">
				{setup.hidden ? 'Show Setup in the sidebar' : 'Hide Setup from the sidebar'}
			</button>
		{/if}
	{/snippet}
</PageHeader>

{#if data.items.length}
	<Checklist items={data.items} reachable={settingsPlace(data.me)} {admin} />
{:else}
	<EmptyState line="Nothing to set up." testid="setup-empty" />
{/if}
