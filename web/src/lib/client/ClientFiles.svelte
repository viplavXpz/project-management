<script lang="ts">
	/** Every file of the project for the client: the final files, then the brief. */
	import { istToday, rowDay } from '$lib/format';
	import { formatBytes } from '$lib/media/format';
	import type { BriefFileClient, FinalVersionClient, WithdrawnFinalClient } from '$lib/media/types';
	import { kindLabel, takenBackDay } from '$lib/project/files';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { DOWNLOAD } from '$lib/ui/icons';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import ProjectTabs from '$lib/project/ProjectTabs.svelte';
	import { useMutator } from '$lib/ui/mutate.svelte';
	import BriefFiles from '$lib/files/BriefFiles.svelte';
	import { downloadFile } from '$lib/project/download';
	import { finalStarted } from './finals-seen';

	let { data }: {
		data: {
			id: string;
			head: import('$lib/project/head').ClientHead;
			name: string;
			userId: string;
			archived: boolean;
			previewing: boolean;
			deliveryDate: string | null;
			finals: FinalVersionClient[];
			withdrawn: WithdrawnFinalClient[];
			brief: BriefFileClient[];
			canDownload: boolean;
			canUpload: boolean;
		};
	} = $props();

	const m = useMutator();
	let messages = $state<Record<string, string>>({});
	const finals = $derived([...data.finals].reverse());

	async function get(file: string) {
		messages[file] = '';
		const problem = await downloadFile(m, data.id, file);
		messages[file] = problem;
		if (!problem) finalStarted(data.userId, data.id, file, istToday());
	}
</script>

<div class="page">
	<PageHeader title={data.head.title} parent={data.head.parent} meta={data.head.meta} />
	<ProjectTabs id={data.id} side="client" />
	<h2 class="sr-only">Files</h2>
	{#if data.previewing}
		<p data-testid="preview-note">You're previewing, so files can be viewed but not uploaded, downloaded or removed.</p>
	{/if}

	<section id="finals" aria-labelledby="finals-h" data-guide="final-files">
		<h2 id="finals-h" tabindex="-1">Final files</h2>
		{#if finals.length === 0}
			<div class="empty" data-testid="finals-empty">
				<strong>Not ready yet.</strong>
				<p>
					{data.deliveryDate && data.deliveryDate >= istToday()
						? `They come here on ${rowDay(data.deliveryDate)}, as planned. The date can change; we email you when they are ready.`
						: 'They come here when the project is delivered. We email you when they are ready.'}
				</p>
			</div>
		{/if}
		{#each finals as v (v.id)}
			<div data-testid="final-version">
				<h3>Final {v.client_number}{v.label ? `: ${v.label}` : ''}, {rowDay(istToday(new Date(v.released_at)))}</h3>
				<!-- svelte-ignore a11y_no_redundant_roles -->
				<ul role="list">
					{#each v.items as f (f.file_id)}
						<li data-testid="final-item">
							<div class="what">
								<strong>{f.slot_name}</strong>
								<span>{kindLabel(f.media_kind)}, {formatBytes(f.size_bytes)}</span>
							</div>
							{#if data.canDownload && !data.previewing}
								<button
									type="button"
									class="btn quiet"
									aria-disabled={m.busy ? 'true' : undefined}
									aria-label="Download {f.slot_name}"
									onclick={() => get(f.file_id)}><Icon path={DOWNLOAD} />Download</button
								>
							{/if}
							<div class="wide"><FormMessage message={messages[f.file_id] ?? ''} /></div>
						</li>
					{/each}
				</ul>
			</div>
		{/each}
		{#each data.withdrawn as w (`${w.client_number}-${w.withdrawn_at}`)}
			<p data-testid="withdrawn-final">
				<!-- The same words as the project page and the email (UX 11.5). -->
				Final files (set {w.client_number}){w.label ? `: ${w.label}` : ''} were replaced on {takenBackDay(w.withdrawn_at)}: “{w.reason}”
			</p>
		{/each}
	</section>

	{#key data.id}
		<BriefFiles id={data.id} files={data.brief} canUpload={data.canUpload} archived={data.archived} readOnly={data.previewing} />
	{/key}
</div>

<style>
	.page {
		max-width: 720px;
		margin: 0 auto;
	}
	section {
		margin: 0 0 var(--space-6);
		scroll-margin-top: calc(var(--top) + var(--space-4));
	}
	h2 {
		margin: 0;
		padding-bottom: var(--space-2);
		border-bottom: 1px solid var(--border);
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.empty {
		margin: var(--space-3) 0;
		padding: var(--space-4);
		background: var(--surface-1);
		border-radius: var(--radius-card);
	}
	.empty strong {
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.empty p {
		margin: var(--space-1) 0 0;
	}
	h3 {
		margin: var(--space-3) 0 0;
		font: var(--t-label);
		color: var(--text);
	}
	p {
		margin: var(--space-3) 0;
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	li {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0 var(--space-4);
		min-height: var(--row);
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
	}
	.what {
		display: grid;
		flex: 1 1 0;
		min-width: 0;
	}
	strong {
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.what span {
		font: var(--t-label);
		font-weight: 400;
	}
	.wide {
		flex: 1 0 100%;
	}
</style>
