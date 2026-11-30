<!--
	Final delivery (D8). Studio: every final version on the Delivery milestone with its masters and
	their check status ("Checked (SHA-256)"), uploading masters into an unreleased version,
	Release to client behind a confirm, and the download log. Client: the released masters with
	Download buttons (a logged POST, then the 5-minute attachment URL) and their size and type;
	before any release, "Your final files will appear here". Only actions the API allows are shown.
-->
<script lang="ts">
	import { api, postJson, sendJson } from '$lib/api/client';
	import { formatInstant } from '$lib/format';
	import { formatBytes } from '$lib/media/format';
	import type {
		DownloadLink,
		DownloadLogEntry,
		FinalVersionClient,
		FinalVersionStudio
	} from '$lib/media/types';
	import Uploader from '$lib/upload/Uploader.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { downloadPath, finalStatusText, kindLabel, releaseBlocker } from './files';
	import SlotNameEditor from './SlotNameEditor.svelte';

	type StudioProps = {
		side: 'studio';
		project: string;
		finals: FinalVersionStudio[];
		downloads: DownloadLogEntry[];
		deliveryMilestone: { id: string; name: string } | null;
		archived: boolean;
		readOnly: boolean;
		can: { upload: boolean; release: boolean; manageSlots: boolean; downloadAny: boolean; downloadReleased: boolean };
		/** The delivery milestone's item names (numbering and clashes of new master names). */
		slotNames: string[];
	};
	type ClientProps = {
		side: 'client';
		project: string;
		finals: FinalVersionClient[];
		readOnly: boolean;
		canDownload: boolean;
	};

	let props: StudioProps | ClientProps = $props();

	const mutator = useMutator();
	const busy = $derived(mutator.busy ? 'true' : undefined);
	let messages = $state<Record<string, string>>({});

	/** Ask for a logged download link, then let the browser save the attachment. */
	async function download(fileId: string, key: string) {
		messages[key] = '';
		const result = await mutator.run<DownloadLink>(() => api(fetch, downloadPath(props.project, fileId), { method: 'POST' }), {
			// The studio's download log changes with every link issued; the client's page does not.
			invalidate: props.side === 'studio',
			onOk: (link) => {
				if (link?.url) window.location.assign(link.url);
			}
		});
		messages[key] = messageOf(result);
	}

	// P-6: releasing does not message anyone yet.
	const NOT_NOTIFIED = 'The client isn’t notified automatically yet. Send them the link.';

	async function release(v: FinalVersionStudio, key: string) {
		messages[key] = '';
		const ok = await confirmAction({
			title: 'Release these masters to the client?',
			body: `The client can then download the unwatermarked originals of ${v.items.length === 1 ? 'this file' : `these ${v.items.length} files`}, under these names (never the files’ own names):`,
			items: v.items.map((i) => i.slot_name),
			itemsLabel: 'What the client will see:',
			after: `A release cannot be taken back, and released masters cannot be changed. Each download is logged. ${NOT_NOTIFIED}`,
			confirmLabel: 'Release to client'
		});
		if (!ok) return;
		const result = await mutator.run(
			() => api(fetch, `/api/projects/${encodeURIComponent(props.project)}/versions/${encodeURIComponent(v.id)}/release`, { method: 'POST' }),
			{ done: `Released to the client. ${NOT_NOTIFIED}` }
		);
		messages[key] = messageOf(result, { confirmed: true });
	}

	const deliveryLink = $derived(
		typeof window === 'undefined' ? `/projects/${props.project}/delivery` : `${window.location.origin}/projects/${props.project}/delivery`
	);
	let copyStatus = $state('');
	async function copyLink(field: HTMLInputElement | null) {
		copyStatus = '';
		try {
			await navigator.clipboard.writeText(deliveryLink);
			copyStatus = 'Link copied. Paste it into your message to the client.';
		} catch {
			copyStatus = 'The link could not be copied here: select it and copy it yourself.';
			field?.select();
		}
	}

	/** Replace uploaders that are open, and whether each is still sending (kept open, F-3). */
	let replacing = $state<Record<string, boolean>>({});
	let replaceBusy = $state<Record<string, boolean>>({});

	/** Take a master out of an unreleased final version (P-2), and drop its item when nothing else
	 *  holds it, so its name is free again. */
	async function removeMaster(v: FinalVersionStudio, item: FinalVersionStudio['items'][number]) {
		messages[item.file_id] = '';
		const ok = await confirmAction({
			title: `Remove ${item.slot_name} from final version ${v.number}?`,
			body: 'The master is taken out of this final version. You can upload another one in its place.',
			confirmLabel: 'Remove master',
			cancelLabel: 'Keep it',
			danger: true
		});
		if (!ok) return;
		const base = `/api/projects/${encodeURIComponent(props.project)}`;
		const deliveryId = props.side === 'studio' ? props.deliveryMilestone?.id : null;
		const othersHold = props.side === 'studio' && props.finals.some((o) => o.id !== v.id && o.items.some((i) => i.slot_id === item.slot_id));
		const result = await mutator.run(
			async () => {
				const res = await sendJson(fetch, 'DELETE', `${base}/versions/${encodeURIComponent(v.id)}/items/${encodeURIComponent(item.slot_id)}`);
				if (res.ok && deliveryId && !othersHold) {
					// Best effort: an item still used elsewhere is kept (`slot_in_use`), which is fine.
					await sendJson(fetch, 'DELETE', `${base}/milestones/${encodeURIComponent(deliveryId)}/slots/${encodeURIComponent(item.slot_id)}`).catch(() => null);
				}
				return res;
			},
			{ done: `${item.slot_name} removed from final version ${v.number}.` }
		);
		messages[item.file_id] = messageOf(result, { confirmed: true });
	}

	/** Delete a final version that was never released (P-2: a mistaken or empty one). */
	async function deleteFinal(v: FinalVersionStudio, key: string) {
		messages[key] = '';
		const ok = await confirmAction({
			title: `Delete final version ${v.number}?`,
			body: `It has ${v.items.length === 1 ? '1 master' : `${v.items.length} masters`} and was never released, so the client has not seen it. Its record stays in the history.`,
			confirmLabel: 'Delete final version',
			cancelLabel: 'Keep it',
			danger: true
		});
		if (!ok) return;
		const result = await mutator.run(
			() => sendJson(fetch, 'DELETE', `/api/projects/${encodeURIComponent(props.project)}/versions/${encodeURIComponent(v.id)}`),
			{ done: `Final version ${v.number} deleted.` }
		);
		messages[key] = messageOf(result, { confirmed: true });
	}

	async function startFinal(milestone: string) {
		messages.start = '';
		const result = await mutator.run(
			() => postJson(fetch, `/api/projects/${encodeURIComponent(props.project)}/versions`, { milestone_id: milestone, kind: 'final' }),
			{ done: 'Final version started. Add the master files.' }
		);
		messages.start = messageOf(result);
	}

	function statusIcon(status: string): string {
		if (status === 'ready') return '✓';
		if (status === 'failed' || status === 'corrupt' || status === 'rejected') return '!';
		return '…';
	}

	function slotOf(fileId: string): string {
		if (props.side !== 'studio') return '';
		for (const v of props.finals) {
			const item = v.items.find((i) => i.file_id === fileId);
			if (item) return `${item.slot_name} (final version ${v.number})`;
		}
		return 'A removed file';
	}
</script>

{#if props.side === 'studio'}
	{@const s = props}
	{@const open = s.finals.some((v) => !v.released_at)}
	{#if s.can.upload && !s.archived && !s.readOnly && !open}
		<div class="start">
			{#if s.deliveryMilestone}
				<button class="btn" type="button" aria-disabled={busy} onclick={() => startFinal(s.deliveryMilestone!.id)}>
					{s.finals.length === 0 ? 'Start the final version' : 'Start another final version'}
				</button>
				<p class="hint">It goes on the "{s.deliveryMilestone.name}" milestone. Then add one master per item.</p>
			{:else}
				<p class="muted">Add a final delivery milestone to the plan first.</p>
			{/if}
			<FormMessage message={messages.start ?? ''} />
		</div>
	{/if}

	{#if s.finals.length === 0}
		<p class="muted" data-testid="no-finals">No final version yet.</p>
	{/if}

	{#each s.finals as v (v.id)}
		{@const blocker = releaseBlocker(v.items)}
		{@const mayDownload = s.can.downloadAny || (!!v.released_at && s.can.downloadReleased)}
		{@const editable = !v.released_at && s.can.upload && !s.archived && !s.readOnly}
		<article class="card version" data-testid="final-version" aria-labelledby="v-{v.id}">
			<header class="head">
				<h2 id="v-{v.id}" data-focus-title>
					Final version {v.number}{#if v.label}: {v.label}{/if}
				</h2>
				<p class="state">
					{#if v.released_at}
						<span aria-hidden="true">✓</span> Released to the client {formatInstant(v.released_at)}
						{#if v.client_number}(the client sees "Final {v.client_number}"){/if}
					{:else}
						<span aria-hidden="true">○</span> Not released yet: the client cannot see these files.
					{/if}
				</p>
			</header>

			{#if v.items.length === 0}
				<p class="muted">No master files yet.</p>
			{:else}
				<ul class="items" aria-label="Master files">
					{#each v.items as item (item.file_id)}
						{@const rkey = `${v.id}:${item.slot_id}`}
						<li class="item" data-testid="final-item">
							<div class="main">
								<h3 class="slot">{item.slot_name}</h3>
								<p class="muted facts">{item.original_name} · {kindLabel(item.media_kind)} · {formatBytes(item.size_bytes)}</p>
								<p class="status" class:bad={statusIcon(item.status) === '!'}>
									<span aria-hidden="true">{statusIcon(item.status)}</span>
									{finalStatusText(item.status, item.failure_code)}
								</p>
							</div>
							{#if mayDownload && !s.readOnly && item.status === 'ready'}
								<div class="side">
									<button class="btn secondary small" type="button" aria-disabled={busy} onclick={() => download(item.file_id, item.file_id)}>
										Download <span class="sr-only">{item.slot_name}</span>
									</button>
								</div>
							{/if}
							{#if editable}
								<!-- P-1, P-2: a master can be renamed, replaced or removed until the release. -->
								<div class="row-actions" data-testid="master-actions">
									{#if s.can.manageSlots && s.deliveryMilestone}
										<SlotNameEditor
											projectId={s.project}
											milestoneId={s.deliveryMilestone.id}
											slot={{ id: item.slot_id, name: item.slot_name }}
											taken={s.slotNames.filter((n) => n !== item.slot_name)}
										/>
									{/if}
									<button
										type="button"
										class="link-button"
										aria-expanded={replacing[rkey] ? 'true' : 'false'}
										aria-disabled={replacing[rkey] && replaceBusy[rkey] ? 'true' : undefined}
										onclick={() => {
											if (replacing[rkey] && replaceBusy[rkey]) return;
											// Bound to the uploader's `busy`, which can't be bound to `undefined`.
											replaceBusy[rkey] ??= false;
											replacing[rkey] = !replacing[rkey];
										}}
										data-testid="replace-master"
									>
										{replacing[rkey] ? 'Close' : 'Replace'}<span class="sr-only">{' '}{item.slot_name}</span>
									</button>
									<button type="button" class="link-button danger-link" aria-disabled={busy} onclick={() => removeMaster(v, item)} data-testid="remove-master">
										Remove<span class="sr-only">{' '}{item.slot_name}</span>
									</button>
								</div>
								{#if replacing[rkey]}
									<div class="replace">
										<Uploader
											project={s.project}
											purpose="final"
											versionId={v.id}
											slot={{ id: item.slot_id }}
											title={`Replace the master of ${item.slot_name}`}
											level={4}
											bind:busy={replaceBusy[rkey]}
										/>
										{#if replaceBusy[rkey]}
											<p class="hint">The new master is still being sent, so this stays open. Cancel the upload to stop it.</p>
										{/if}
									</div>
								{/if}
							{/if}
							<FormMessage message={messages[item.file_id] ?? ''} />
						</li>
					{/each}
				</ul>
			{/if}

			{#if editable}
				<div class="upload">
					<Uploader
						project={s.project}
						purpose="final"
						versionId={v.id}
						title="Add master files"
						level={3}
						names={{
							base: null,
							taken: s.slotNames,
							inVersion: v.items.map((i) => i.slot_name),
							emptyHint:
								'They are also the names of the files the client downloads. Leave a name empty and it is called “Master” with the next number (Master 1, Master 2, …).'
						}}
					/>
				</div>
			{/if}

			{#if !v.released_at && s.can.release && !s.archived && !s.readOnly}
				<div class="release">
					{#if blocker}
						<p class="hint" data-testid="release-blocked">{blocker}</p>
					{:else}
						<button class="btn" type="button" aria-disabled={busy} onclick={() => release(v, `release-${v.id}`)}>
							Release to client
						</button>
					{/if}
					<!-- P-2: a mistaken final version (empty, or with the wrong masters) can go. -->
					<button type="button" class="link-button danger-link" aria-disabled={busy} onclick={() => deleteFinal(v, `release-${v.id}`)} data-testid="delete-final">
						Delete final version {v.number}
					</button>
					<FormMessage message={messages[`release-${v.id}`] ?? ''} />
				</div>
			{/if}
			{#if v.released_at}
				{@const fieldId = `link-${v.id}`}
				<div class="send-link" data-testid="send-link">
					<p class="hint">{NOT_NOTIFIED}</p>
					<div class="link-row">
						<label class="sr-only" for={fieldId}>Link to the client’s Final delivery page</label>
						<input id={fieldId} class="field" type="text" readonly value={deliveryLink} onfocus={(e) => e.currentTarget.select()} />
						<button type="button" class="btn secondary small" onclick={() => copyLink(document.getElementById(fieldId) as HTMLInputElement | null)}>
							Copy link<span class="sr-only">{' '}to the client’s Final delivery page</span>
						</button>
					</div>
					<p class="sr-only" role="status" aria-live="polite">{copyStatus}</p>
				</div>
			{/if}
		</article>
	{/each}

	<section class="log" aria-labelledby="log-heading">
		<h2 id="log-heading">Download log</h2>
		<p class="muted">Each entry is a download link issued for a final master (links work for 5 minutes).</p>
		{#if s.downloads.length === 0}
			<p class="muted" data-testid="log-empty">No downloads yet.</p>
		{:else}
			<ul class="entries" data-testid="download-log">
				{#each [...s.downloads].reverse() as d, i (`${d.file_id}-${d.at}-${i}`)}
					<li>
						<!-- QA3-9: Svelte drops a space at the start of an element, so it is an expression. -->
						<span class="who">{d.who}{#if d.side === 'client'}<span class="client-tag">{' (client)'}</span>{/if}</span>
						<span class="muted">downloaded {slotOf(d.file_id)}</span>
						<time datetime={d.at}>{formatInstant(d.at)}</time>
					</li>
				{/each}
			</ul>
		{/if}
	</section>
{:else}
	{@const c = props}
	{#if c.finals.length === 0}
		<div class="card empty" data-testid="finals-empty">
			<h2>Your final files will appear here</h2>
			<p class="muted">Once the studio releases the final masters, you can download them here, without a watermark.</p>
		</div>
	{:else}
		{#each c.finals as v (v.id)}
			<article class="card version" data-testid="final-version" aria-labelledby="v-{v.id}">
				<header class="head">
					<h2 id="v-{v.id}" data-focus-title>Final {v.client_number}{#if v.label}: {v.label}{/if}</h2>
					<p class="state">Released {formatInstant(v.released_at)}</p>
				</header>
				<ul class="items" aria-label="Final files">
					{#each v.items as item (item.file_id)}
						<li class="item" data-testid="final-item">
							<div class="main">
								<h3 class="slot">{item.slot_name}</h3>
								<p class="muted facts">{kindLabel(item.media_kind)} · {formatBytes(item.size_bytes)}</p>
							</div>
							{#if c.canDownload && !c.readOnly}
								<div class="side">
									<button class="btn small" type="button" aria-disabled={busy} onclick={() => download(item.file_id, item.file_id)}>
										Download <span class="sr-only">{item.slot_name}</span>
									</button>
								</div>
							{/if}
							<FormMessage message={messages[item.file_id] ?? ''} />
						</li>
					{/each}
				</ul>
				{#if !c.canDownload}
					<p class="hint">Your role on this project can't download final files. Ask your project lead.</p>
				{/if}
			</article>
		{/each}
	{/if}
{/if}

<style>
	.start {
		margin-bottom: var(--space-5);
	}
	.version {
		margin-bottom: var(--space-5);
	}
	.head h2 {
		margin: 0;
		font-size: 1.15rem;
	}
	.state {
		margin: var(--space-1) 0 var(--space-4);
		color: var(--text-2);
	}
	.items {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-3);
	}
	.item {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
		align-items: center;
		justify-content: space-between;
		padding: var(--space-3);
		background: var(--surface-2);
		border-radius: var(--radius-input);
	}
	.item .main {
		flex: 1 1 16rem;
	}
	.item :global(.form-message) {
		flex-basis: 100%;
	}
	.slot {
		margin: 0;
		font-size: 1rem;
	}
	.facts,
	.status {
		margin: var(--space-1) 0 0;
	}
	.status.bad {
		color: var(--danger);
	}
	.row-actions {
		flex-basis: 100%;
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 0 var(--space-4);
	}
	.replace {
		flex-basis: 100%;
		display: grid;
		gap: var(--space-2);
	}
	.danger-link {
		color: var(--danger);
	}
	.release {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2) var(--space-4);
	}
	.release :global(.form-message),
	.release .hint {
		flex-basis: 100%;
	}
	.send-link {
		margin-top: var(--space-4);
		display: grid;
		gap: var(--space-2);
	}
	.send-link p {
		margin: 0;
	}
	.link-row {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
	}
	.link-row .field {
		flex: 1 1 14rem;
		min-width: 0;
		min-height: 44px;
	}
	.upload,
	.release {
		margin-top: var(--space-4);
	}
	.log {
		margin-top: var(--space-6);
	}
	.entries {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-2);
	}
	.entries li {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
	}
	.who {
		color: var(--text-strong);
	}
	.client-tag {
		color: var(--client);
	}
	.empty h2 {
		font-size: 1.15rem;
	}
	@media (max-width: 480px) {
		.version {
			padding: var(--space-4);
		}
		.item .side,
		.item .side .btn {
			width: 100%;
		}
	}
</style>
