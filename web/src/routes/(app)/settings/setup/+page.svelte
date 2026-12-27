<script lang="ts">
	/**
	 * Settings > System > Setup (spec Part 3): the checklist in full, "1 of 3 done", and the
	 * sidebar's block: "Hide from the sidebar" in "…", then "Show in the sidebar" (kept per person
	 * in this browser). The block takes this page's answer, so the two agree. A preview reads it and
	 * changes nothing.
	 */
	import { onMount } from 'svelte';
	import Checklist from '$lib/setup/Checklist.svelte';
	import { progress } from '$lib/setup/setup';
	import { setup } from '$lib/setup/store.svelte';
	import { settingsPlace } from '$lib/shell/items';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';

	let { data } = $props();

	$effect(() => setup.give(data.items));

	// Whether it is hidden is known in the browser only: no control until then.
	let mounted = $state(false);
	onMount(() => (mounted = true));
	// One count, the sidebar's (UI audit 23 Dec, no. 77: the block said "0 of 2" and this page
	// "0 of 3"): what the person can fix, as the server group's own line says ("not in your count").
	const count = $derived(progress(data.items));
	const offers = $derived(mounted && !data.readOnly && data.items.length > 0);
	const admin = $derived(data.me.studio_caps.includes('settings.manage'));
</script>

<svelte:head>
	<title>Setup · Settings · Xperienz</title>
</svelte:head>

<PageHeader
	title="Setup"
	meta={count.total > 0 ? `${count.done} of ${count.total} done` : undefined}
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
