<script lang="ts">
	import FeedbackBoard from '$lib/review/FeedbackBoard.svelte';
	import { provideMutator } from '$lib/ui/mutate.svelte';

	let { data } = $props();
	provideMutator();
</script>

<svelte:head>
	<title>Feedback · {data.project.name} · Xperienz</title>
</svelte:head>

<p><a class="back" href="/projects/{data.id}">← {data.project.name}</a></p>

{#key data.id}
	<FeedbackBoard
		projectId={data.id}
		projectName={data.project.name}
		projectCode={data.project.code}
		initial={data.board}
		people={data.people}
		me={data.me}
		can={data.can}
		previewing={data.previewing}
	/>
{/key}

<style>
	.back {
		display: inline-flex;
		align-items: center;
		min-height: 44px;
		color: var(--text-strong);
	}
</style>
