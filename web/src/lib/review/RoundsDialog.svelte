<!--
	The rounds of the project, opened from the room's "..." (studio): what the feedback board showed above
	its table. One line each, and "Mark not counted" with a reason for those who may.
-->
<script lang="ts">
	import { api } from '$lib/api/client';
	import Dialog from '$lib/ui/Dialog.svelte';
	import RoundHistory from './RoundHistory.svelte';
	import type { RoundStudio } from './dialogs';

	let { open = $bindable(false), projectId, canMarkNotCounted, onchanged }: {
		open?: boolean;
		projectId: string;
		canMarkNotCounted: boolean;
		onchanged: () => void;
	} = $props();

	let rounds = $state<RoundStudio[] | null>(null);
	let failed = $state(false);
	async function load() {
		const res = await api(fetch, `/api/projects/${encodeURIComponent(projectId)}/rounds`).catch(() => null);
		failed = !res?.ok;
		if (res?.ok) rounds = (await res.json()) as RoundStudio[];
	}
	$effect(() => {
		if (open) void load();
	});
</script>

<Dialog bind:open title="Review rounds" size="lg" class="rounds-dialog">
	{#if rounds}
		<RoundHistory
			{projectId}
			{rounds}
			audience="studio"
			{canMarkNotCounted}
			onchanged={() => {
				void load();
				onchanged();
			}}
		/>
	{:else}
		<p role="status">{failed ? 'Could not load the rounds. Close this and try again.' : 'Loading'}</p>
	{/if}
	<div class="ui-dialog__actions"><button type="button" class="btn quiet" onclick={() => (open = false)}>Close</button></div>
</Dialog>
