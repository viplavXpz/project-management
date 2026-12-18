<!-- The brief chosen on "New project", being sent from the new project's page. Nothing without it. -->
<script lang="ts">
	import { onDestroy, onMount, untrack } from 'svelte';
	import { beforeNavigate } from '$app/navigation';
	import { createUploader } from '$lib/upload/client.svelte';
	import { guardNavigation } from '$lib/upload/leave';
	import UploadList from '$lib/upload/UploadList.svelte';
	import { sendingLine } from './brief-sending';
	import { takeBrief } from './pending-brief';

	let { projectId, sending = $bindable('') }: { projectId: string; sending?: string } = $props();

	const uploader = untrack(() => createUploader({ project: projectId, purpose: 'brief' }));
	onMount(() => {
		const files = takeBrief(projectId);
		if (files.length > 0) uploader.add(files, {});
	});
	onDestroy(() => uploader.destroy());
	beforeNavigate((nav) => guardNavigation(nav, uploader.busy));
	$effect(() => {
		sending = sendingLine(uploader.items.map((i) => i.state));
	});
	$effect(() => {
		if (!uploader.busy) return;
		const warn = (e: BeforeUnloadEvent) => e.preventDefault();
		window.addEventListener('beforeunload', warn);
		return () => window.removeEventListener('beforeunload', warn);
	});
</script>

{#if uploader.items.length > 0}
	<section aria-label="Brief" data-testid="brief-upload">
		<UploadList {uploader} />
		<p class="sr-only" role="status">{uploader.announcement}</p>
	</section>
{/if}

<style>
	section {
		margin: 0 0 var(--space-6);
	}
</style>
