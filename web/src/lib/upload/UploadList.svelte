<!--
	The rows of one uploader, with their Pause/Resume, Cancel and Remove actions (shared by the
	uploader and the page's "Unfinished uploads" box). After a row goes away focus moves to the
	list heading, or, when no row is left, to `fallback()` (the uploader's choose button), never
	to the top of the page (F-8).
-->
<script lang="ts">
	import { tick } from 'svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf } from '$lib/ui/mutate.svelte';
	import type { Uploader, UploadItem } from './client.svelte';
	import UploadRow from './UploadRow.svelte';

	let {
		uploader,
		level = 3,
		fallback
	}: {
		uploader: Uploader;
		/** Heading level of the list title. */
		level?: 3 | 4 | 5;
		/** Where focus goes when the last row is removed. */
		fallback?: () => HTMLElement | null | undefined;
	} = $props();

	let heading: HTMLElement | undefined = $state();
	let rowErrors = $state<Record<string, string>>({});

	/** Focus the list heading (after files are added), or the fallback when the list is empty. */
	export async function focus() {
		await tick();
		if (heading?.isConnected) heading.focus();
		else fallback?.()?.focus();
	}

	function toggle(item: UploadItem) {
		rowErrors[item.id] = '';
		if (item.state === 'paused' || item.state === 'failed') void uploader.resume(item.id);
		else uploader.pause(item.id);
	}

	async function cancel(item: UploadItem) {
		rowErrors[item.id] = '';
		const trigger = document.activeElement as HTMLElement | null;
		if (item.sessionId) {
			const ok = await confirmAction({
				title: `Cancel the upload of ${item.name}?`,
				body: 'What has been sent so far is discarded, and the file has to be uploaded again from the start.',
				confirmLabel: 'Cancel upload',
				cancelLabel: 'Keep uploading',
				danger: true
			});
			if (!ok) {
				trigger?.focus();
				return;
			}
		}
		const result = await uploader.cancel(item.id);
		if (result.status !== 'ok') {
			rowErrors[item.id] = messageOf(result, { confirmed: !!item.sessionId });
			return;
		}
		if (!uploader.items.some((i) => i.id === item.id)) await focus();
	}

	async function remove(item: UploadItem) {
		uploader.remove(item.id);
		await focus();
	}
</script>

{#if uploader.items.length > 0}
	<svelte:element this={`h${level}`} class="list-title" tabindex="-1" bind:this={heading} data-testid="upload-list-heading">
		Uploads ({uploader.items.length})
	</svelte:element>
	<ul class="rows">
		{#each uploader.items as item (item.id)}
			<UploadRow
				{item}
				actionError={rowErrors[item.id] ?? ''}
				ontoggle={() => toggle(item)}
				oncancel={() => cancel(item)}
				onremove={() => remove(item)}
			/>
		{/each}
	</ul>
{/if}

<style>
	.list-title {
		margin: 0;
	}
	.list-title:focus {
		outline: none;
	}
	.list-title:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
	}
	ul {
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-3);
	}
</style>
