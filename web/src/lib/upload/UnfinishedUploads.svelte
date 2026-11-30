<!--
	"Unfinished uploads": one box at the top of a page (Versions, Brief, Final delivery) listing
	the uploads of this project that were left unfinished (a closed tab, a lost connection), with
	what each is for, when this browser remembers ("for V3, item Hero 16:9"), and a way to carry
	on by choosing the same file again (P-4). A resumed upload is added to the version and item it
	was started for, whatever is open on the page. Shown only when there is something to show.
-->
<script lang="ts">
	import { onDestroy, onMount, tick, untrack } from 'svelte';
	import { beforeNavigate } from '$app/navigation';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import type { FilePurpose } from '$lib/media/types';
	import { acceptFor } from './plan';
	import { createUploader, type UnfinishedUpload, type UploadItem } from './client.svelte';
	import { guardNavigation } from './leave';
	import UploadList from './UploadList.svelte';

	let {
		project,
		purposes,
		level = 2,
		describe,
		onuploaded
	}: {
		project: string;
		/** The purposes this page uploads (Versions: review and final; Brief: brief; …). */
		purposes: FilePurpose[];
		level?: 2 | 3;
		/** Where an upload goes, in words ("V3, item Hero 16:9"), from this browser's record. */
		describe?: (u: UnfinishedUpload) => string | null;
		onuploaded?: (fileId: string, item: UploadItem) => void;
	} = $props();

	const mutator = useMutator();
	const uploader = untrack(() =>
		createUploader({
			project,
			purpose: purposes[0] ?? 'review',
			unfinishedPurposes: purposes,
			mutator,
			onUploaded: (fileId, item) => onuploaded?.(fileId, item)
		})
	);
	const uid = `unfinished-${Math.random().toString(36).slice(2, 8)}`;
	const accept = $derived(acceptFor(purposes.includes('brief') ? 'brief' : (purposes[0] ?? 'review')));

	let resumeInput: HTMLInputElement | undefined = $state();
	let box: HTMLElement | undefined = $state();
	let list: UploadList | undefined = $state();
	let resumeTarget: string | null = null;
	let errors = $state<Record<string, string>>({});

	onMount(() => {
		void uploader.loadUnfinished();
	});
	onDestroy(() => uploader.destroy());

	$effect(() => {
		if (!uploader.busy) return;
		const warn = (e: BeforeUnloadEvent) => {
			e.preventDefault();
			e.returnValue = '';
		};
		window.addEventListener('beforeunload', warn);
		return () => window.removeEventListener('beforeunload', warn);
	});
	beforeNavigate((nav) => guardNavigation(nav, uploader.busy));

	function where(u: UnfinishedUpload): string {
		const w = describe?.(u) ?? null;
		if (w) return ` for ${w}`;
		if (!u.known && u.purpose !== 'brief') return ' (started in another browser: once it is uploaded, add it to its version with “Add an uploaded file”)';
		return '';
	}

	function choose(u: UnfinishedUpload) {
		errors[u.sessionId] = '';
		resumeTarget = u.sessionId;
		resumeInput?.click();
	}

	async function picked(files: FileList | null | undefined) {
		const target = resumeTarget;
		const file = files?.[0];
		if (resumeInput) resumeInput.value = '';
		if (!target || !file) return;
		const result = await uploader.resumeWith(target, file);
		if (result.ok) await list?.focus();
		else errors[target] = result.message;
	}

	async function discard(u: UnfinishedUpload) {
		errors[u.sessionId] = '';
		const ok = await confirmAction({
			title: `Discard the unfinished upload of ${u.name}?`,
			body: 'What has been sent so far is deleted. You can’t undo this.',
			confirmLabel: 'Discard upload',
			cancelLabel: 'Keep it',
			danger: true
		});
		if (!ok) return;
		const result = await uploader.discard(u.sessionId);
		const message = messageOf(result, { confirmed: true });
		if (message) errors[u.sessionId] = message;
		else {
			await tick();
			box?.querySelector<HTMLElement>('[data-unfinished-title]')?.focus();
		}
	}
</script>

{#if uploader.unfinished.length > 0 || uploader.items.length > 0}
	<section class="unfinished card" aria-labelledby="{uid}-title" data-testid="unfinished-uploads" bind:this={box}>
		<svelte:element this={`h${level}`} id="{uid}-title" class="title" tabindex="-1" data-unfinished-title>
			Unfinished uploads
		</svelte:element>
		{#if uploader.unfinished.length > 0}
			<ul class="list">
				{#each uploader.unfinished as u (u.sessionId)}
					<li class="unfinished-row" data-testid="unfinished-row">
						<p class="text" id="{uid}-{u.sessionId}-text">
							Unfinished: {u.name} ({u.percent} %){where(u)}. Choose the same file to continue.
						</p>
						<div class="actions">
							<button
								type="button"
								class="btn secondary"
								onclick={() => choose(u)}
								aria-describedby={errors[u.sessionId] ? `${uid}-${u.sessionId}-error` : undefined}
							>
								Choose file<span class="sr-only">{' '}to continue {u.name}</span>
							</button>
							<button type="button" class="link-button" onclick={() => discard(u)}>
								Discard<span class="sr-only">{' '}unfinished upload of {u.name}</span>
							</button>
						</div>
						<FormMessage message={errors[u.sessionId] ?? ''} id="{uid}-{u.sessionId}-error" />
					</li>
				{/each}
			</ul>
		{/if}
		<input
			bind:this={resumeInput}
			type="file"
			{accept}
			hidden
			data-testid="resume-input"
			onchange={(e) => picked(e.currentTarget.files)}
		/>
		<UploadList bind:this={list} {uploader} level={(level + 1) as 3 | 4} />
		<p class="sr-only" role="status" aria-live="polite">{uploader.announcement}</p>
	</section>
{/if}

<style>
	.unfinished {
		display: grid;
		gap: var(--space-3);
		margin-bottom: var(--space-5);
		border-color: var(--warning);
	}
	.title {
		margin: 0;
	}
	.title:focus {
		outline: none;
	}
	.list {
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-3);
	}
	.unfinished-row {
		list-style: none;
		padding: var(--space-4);
		border: 1px solid var(--warning);
		border-radius: var(--radius-input);
		display: grid;
		gap: var(--space-2);
	}
	.text {
		margin: 0;
		overflow-wrap: anywhere;
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
	}
</style>
