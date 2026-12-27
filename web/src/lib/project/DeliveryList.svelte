<!--
	The studio's final files (D8), on the project's Files page: every final of the Delivery milestone
	with its files and their check ("Arrived intact"), adding files until it is delivered, Deliver
	behind a confirm, and the download log. Plan 3B D11: delivered files can be taken back with a
	reason the client reads, then delivered again; a taken-back final stays frozen. The client's own
	page is `ClientFiles.svelte`.
-->
<script lang="ts">
	import { onMount, tick } from 'svelte';
	import { invalidateAll } from '$app/navigation';
	import { api, postJson, sendJson } from '$lib/api/client';
	import { clientNotified, loadReach, loadSending, type Reach, type Sending } from '$lib/notify/sending';
	import { formatInstant } from '$lib/format';
	import { formatBytes } from '$lib/media/format';
	import { codeText } from '$lib/admin/errors';
	import type {
		DownloadLogEntry,
		FinalVersionStudio
	} from '$lib/media/types';
	import Uploader from '$lib/upload/Uploader.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import { CHECK, INFO } from '$lib/ui/icons';
	import { downloadFile } from './download';
	import ClientSaid from '$lib/said/ClientSaid.svelte';
	import {
		MAX_WITHDRAW_REASON,
		finalStatusText,
		kindLabel,
		releaseBlocker,
		takenBackDay,
		withdrawReasonProblem
	} from './files';
	import { hasOpenFinal } from './versions';
	import SlotNameEditor from './SlotNameEditor.svelte';

	let s: {
		project: string;
		finals: FinalVersionStudio[];
		downloads: DownloadLogEntry[];
		deliveryMilestone: { id: string; name: string } | null;
		archived: boolean;
		readOnly: boolean;
		can: {
			upload: boolean;
			release: boolean;
			manageSlots: boolean;
			downloadAny: boolean;
			downloadReleased: boolean;
			/** `client_decision.record`: may record the client's approval of the final review. */
			record?: boolean;
			/** `client.invite`: may read the client's people. */
			people?: boolean;
		};
		/** The delivery milestone's item names (numbering and clashes of new names). */
		slotNames: string[];
	} = $props();

	/** A taken-back final stays frozen, so it does not keep another one from being started. */
	const open = $derived(hasOpenFinal(s.finals));
	const mutator = useMutator();
	const busy = $derived(mutator.busy ? 'true' : undefined);
	let messages = $state<Record<string, string>>({});

	async function download(fileId: string) {
		messages[fileId] = '';
		messages[fileId] = await downloadFile(mutator, s.project, fileId);
		// The download log has one more line.
		if (!messages[fileId]) await invalidateAll().catch(() => {});
	}

	// What the studio reads about telling the client follows the sending configuration (STUDIO-3).
	let sending = $state<Sending | null>(null);
	let reach = $state<Reach | null>(null);
	async function loadTold() {
		sending = await loadSending();
		// Only a person who may read the client's people asks for them (else a 404 in the console).
		if (s.can.people) reach = await loadReach(s.project);
	}
	onMount(loadTold);
	const NOT_NOTIFIED = $derived(clientNotified(sending, reach));

	async function release(v: FinalVersionStudio, key: string) {
		messages[key] = '';
		const again = !!v.withdrawn_at;
		// The question says how the client is told: never before that is known.
		await loadTold();
		const ok = await confirmAction({
			title: again ? 'Deliver these files to the client again?' : 'Deliver these files to the client?',
			body: `They can then download the originals, without a watermark: ${v.items.length === 1 ? '1 file' : `${v.items.length} files`}, under these names (never the files’ own names).`,
			items: v.items.map((i) => i.slot_name),
			itemsLabel: 'What the client will see:',
			after: `You can take them back later; anything the client already downloaded stays with them. ${NOT_NOTIFIED}`,
			confirmLabel: again ? 'Deliver again' : 'Deliver to client'
		});
		if (!ok) return;
		await releaseNow(v, key, again);
	}

	async function releaseNow(v: FinalVersionStudio, key: string, again: boolean) {
		gate[key] = null;
		const result = await mutator.run(
			() => api(fetch, `/api/projects/${encodeURIComponent(s.project)}/versions/${encodeURIComponent(v.id)}/release`, { method: 'POST' }),
			{ done: `${again ? 'Delivered again' : 'Delivered to the client'}. ${NOT_NOTIFIED}` }
		);
		if (result.status === 'error' && result.code === 'not_approved' && result.res) {
			// Plan 4 D23: no override. Name the review whose approval releases the finals.
			try {
				const body = (await result.res.clone().json()) as { final_review?: FinalReviewRef };
				if (body.final_review) {
					gate[key] = body.final_review;
					messages[key] = `The client has not approved Version ${body.final_review.client_number} of ${body.final_review.milestone_name} in the portal.`;
					return;
				}
			} catch {
				// Fall through to the plain sentence.
			}
		}
		messages[key] =
			result.status === 'error' && result.code === 'plan_not_confirmed'
				? 'The client has not confirmed a plan yet. Confirm it with them (or record their confirmation) before delivering.'
				: messageOf(result, { confirmed: true });
	}

	// ---- The release gate (Plan 4 D23): the review whose approval releases, per final. ----
	type FinalReviewRef = { milestone_id: string; milestone_name: string; version_id: string; client_number: number };
	let gate = $state<Record<string, FinalReviewRef | null>>({});

	/** "Record the client's answer" about the review the gate names; once the approval is recorded the files go. */
	let said = $state(false);
	let saidFor = $state<{ v: FinalVersionStudio; key: string; versionId: string } | null>(null);
	function recordThenRelease(v: FinalVersionStudio, key: string) {
		const r = gate[key];
		if (!r) return;
		saidFor = { v, key, versionId: r.version_id };
		said = true;
	}
	function saidSo(approved: boolean) {
		if (approved && saidFor) void releaseNow(saidFor.v, saidFor.key, !!saidFor.v.withdrawn_at);
	}

	// ---- Taking a release back (Plan 3B D11): a modal dialog with a required reason. ----
	let reasonInput: HTMLTextAreaElement | undefined = $state();
	let withdrawing = $state<FinalVersionStudio | null>(null);
	let reason = $state('');
	let reasonProblem = $state<string | null>(null);
	let withdrawTried = $state(false);

	/** Opens the dialog; focus goes back to the button that opened it when it closes (Dialog). */
	function openWithdraw(v: FinalVersionStudio) {
		messages[`release-${v.id}`] = '';
		withdrawing = v;
		reason = '';
		reasonProblem = null;
		withdrawTried = false;
	}

	function closeWithdraw() {
		withdrawing = null;
	}

	// Once the person has tried to confirm, the message follows their edits.
	$effect(() => {
		const text = reason;
		if (withdrawTried) reasonProblem = withdrawReasonProblem(text);
	});

	async function confirmWithdraw(event: SubmitEvent) {
		event.preventDefault();
		const v = withdrawing;
		if (!v) return;
		withdrawTried = true;
		reasonProblem = withdrawReasonProblem(reason);
		if (reasonProblem) {
			reasonInput?.focus();
			return;
		}
		const text = reason.trim();
		const key = `release-${v.id}`;
		closeWithdraw();
		const result = await mutator.run(
			() =>
				postJson(fetch, `/api/projects/${encodeURIComponent(s.project)}/versions/${encodeURIComponent(v.id)}/withdraw`, {
					reason: text
				}),
			{ done: `Final ${v.number} taken back from the client.` }
		);
		messages[key] = messageOf(result, { confirmed: true });
	}

	const deliveryLink = $derived(
		typeof window === 'undefined' ? `/projects/${s.project}/files#finals` : `${window.location.origin}/projects/${s.project}/files#finals`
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
			title: `Remove ${item.slot_name} from Final ${v.number}?`,
			body: 'The file is taken out of this final. You can add another one in its place.',
			confirmLabel: 'Remove file',
			cancelLabel: 'Keep it',
			danger: true
		});
		if (!ok) return;
		const base = `/api/projects/${encodeURIComponent(s.project)}`;
		const deliveryId = s.deliveryMilestone?.id;
		const othersHold = s.finals.some((o) => o.id !== v.id && o.items.some((i) => i.slot_id === item.slot_id));
		const result = await mutator.run(
			async () => {
				const res = await sendJson(fetch, 'DELETE', `${base}/versions/${encodeURIComponent(v.id)}/items/${encodeURIComponent(item.slot_id)}`);
				if (res.ok && deliveryId && !othersHold) {
					// Best effort: an item still used elsewhere is kept (`slot_in_use`), which is fine.
					await sendJson(fetch, 'DELETE', `${base}/milestones/${encodeURIComponent(deliveryId)}/slots/${encodeURIComponent(item.slot_id)}`).catch(() => null);
				}
				return res;
			},
			{ done: `${item.slot_name} removed from Final ${v.number}.` }
		);
		messages[item.file_id] = messageOf(result, { confirmed: true });
	}

	/** Delete a final version that was never released (P-2: a mistaken or empty one). */
	async function deleteFinal(v: FinalVersionStudio, key: string) {
		messages[key] = '';
		const ok = await confirmAction({
			title: `Delete Final ${v.number}?`,
			body: `It has ${v.items.length === 1 ? '1 file' : `${v.items.length} files`} and was never delivered, so the client has not seen it. Its record stays in the history.`,
			confirmLabel: 'Delete it',
			cancelLabel: 'Keep it',
			danger: true
		});
		if (!ok) return;
		const result = await mutator.run(
			() => sendJson(fetch, 'DELETE', `/api/projects/${encodeURIComponent(s.project)}/versions/${encodeURIComponent(v.id)}`),
			{ done: `Final ${v.number} deleted.` }
		);
		messages[key] = messageOf(result, { confirmed: true });
	}

	async function startFinal(milestone: string) {
		messages.start = '';
		const result = await mutator.run(
			() => postJson(fetch, `/api/projects/${encodeURIComponent(s.project)}/versions`, { milestone_id: milestone, kind: 'final' }),
			{ done: 'Started. Add the files.' }
		);
		messages.start = messageOf(result);
		if (result.status !== 'ok') return;
		// The file chooser opens by itself: one press from "Add final files" to choosing them.
		await tick();
		document.querySelector<HTMLInputElement>('[data-testid="final-version"] .upload input[type="file"]')?.click();
	}

	function statusIcon(status: string): 'ready' | 'bad' | 'busy' {
		if (status === 'ready') return 'ready';
		if (status === 'failed' || status === 'corrupt' || status === 'rejected') return 'bad';
		return 'busy';
	}

	function slotOf(fileId: string): string {
		for (const v of s.finals) {
			const item = v.items.find((i) => i.file_id === fileId);
			if (item) return `${item.slot_name} (Final ${v.number})`;
		}
		return 'A removed file';
	}
</script>

{#snippet startButton()}
	{#if s.can.upload && !s.archived && !s.readOnly && !open}
		<div class="start">
			{#if s.deliveryMilestone}
				<!-- A section's add button is quiet, like Brief's "Add brief files" (review 4.5); the
				     filled one on this page is Release, once there is something to release. -->
				<button class="btn quiet" type="button" aria-disabled={busy} onclick={() => startFinal(s.deliveryMilestone!.id)}>
					{s.finals.length === 0 ? 'Add final files' : 'Add other final files'}
				</button>
			{/if}
			<FormMessage message={messages.start ?? ''} />
		</div>
	{/if}
{/snippet}

	{#if s.finals.length > 0}{@render startButton()}{/if}

	{#if s.finals.length === 0}
		<EmptyState testid="no-finals" line={s.can.upload && !s.archived && !s.readOnly && !s.deliveryMilestone ? 'No final files yet. Add a final delivery milestone to the plan first.' : 'No final files yet.'} />
	{/if}
	<!-- The same order as the brief: the heading, one empty sentence, the button under it. -->
	{#if s.finals.length === 0}{@render startButton()}{/if}

	{#each s.finals as v (v.id)}
		{@const blocker = releaseBlocker(v.items)}
		{@const mayDownload = s.can.downloadAny || (!!v.released_at && s.can.downloadReleased)}
		<!-- Released once (even if taken back since): frozen, never changed or deleted. -->
		{@const editable = !v.ever_released && s.can.upload && !s.archived && !s.readOnly}
		<article class="version" data-testid="final-version" aria-labelledby="v-{v.id}">
			<header class="head">
				<h3 id="v-{v.id}" data-focus-title>
					Final {v.number}{#if v.label}: {v.label}{/if}
				</h3>
				<p class="state">
					{#if v.released_at}
						Delivered {formatInstant(v.released_at)}
						{#if v.client_number && v.client_number !== v.number}(the client sees "Final {v.client_number}"){/if}
					{:else if v.withdrawn_at}
						<span data-testid="withdrawn-line">
							Taken back on {takenBackDay(v.withdrawn_at)}{#if v.withdraw_reason}: {v.withdraw_reason}{/if}
						</span>
						<span class="block muted"
							>The client no longer sees these files.</span
						>
					{:else}
						Not delivered yet: the client cannot see these files.
					{/if}
				</p>
			</header>

			{#if v.items.length === 0}
				<EmptyState line="No files yet." />
			{:else}
				<ul class="items" aria-label="Final files">
					{#each v.items as item (item.file_id)}
						{@const rkey = `${v.id}:${item.slot_id}`}
						<li class="item" data-testid="final-item">
							<div class="main">
								<h4 class="slot" data-testid="slot-name">{item.slot_name}</h4>
								<p class="muted facts">{item.original_name}, {kindLabel(item.media_kind)}, {formatBytes(item.size_bytes)}</p>
								<p class="status" class:bad={statusIcon(item.status) === 'bad'}>
									<span aria-hidden="true" class="mark">
										{#if statusIcon(item.status) === 'ready'}<Icon path={CHECK} size={16} />{:else if statusIcon(item.status) === 'bad'}<Icon path={INFO} size={16} />{:else}…{/if}
									</span>
									{finalStatusText(item.status, item.failure_code)}
								</p>
							</div>
							{#if mayDownload && !s.readOnly && item.status === 'ready'}
								<div class="side">
									<button class="btn quiet" type="button" aria-disabled={busy} onclick={() => download(item.file_id)}>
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
										class="btn quiet small"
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
									<button type="button" class="btn quiet small danger-link" aria-disabled={busy} onclick={() => removeMaster(v, item)} data-testid="remove-master">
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
											title={`Replace ${item.slot_name}`}
											level={4}
											bind:busy={replaceBusy[rkey]}
										/>
										{#if replaceBusy[rkey]}
											<p class="hint">The new file is still being sent, so this stays open. Cancel the upload to stop it.</p>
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
				<div class="upload" class:second={!blocker}>
					<Uploader
						project={s.project}
						purpose="final"
						versionId={v.id}
						title="Add files"
						level={4}
						names={{
							base: null,
							taken: s.slotNames,
							inVersion: v.items.map((i) => i.slot_name),
							emptyHint:
								'They are also the names of the files the client downloads. Leave a name empty and it is called “Final file” with the next number.'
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
							{v.withdrawn_at ? 'Deliver again' : 'Deliver to client'}
						</button>
					{/if}
					{#if !v.ever_released}
						<!-- P-2: a mistaken final version (empty, or with the wrong masters) can go. -->
						<button type="button" class="btn quiet small danger-link" aria-disabled={busy} onclick={() => deleteFinal(v, `release-${v.id}`)} data-testid="delete-final">
							Delete Final {v.number}
						</button>
					{/if}
					<FormMessage message={messages[`release-${v.id}`] ?? ''} />
					{#if gate[`release-${v.id}`]}
						<div class="gate" data-testid="release-gate">
							{#if s.can.record}
								<button type="button" class="btn quiet" aria-disabled={busy} onclick={() => recordThenRelease(v, `release-${v.id}`)}>
									Record the client's answer
								</button>
								<p class="hint">If they approved outside the portal, record it with how and when; then the files are delivered.</p>
							{:else}
								<p class="hint">A Lead Artist can record the client's approval if they gave it outside the portal.</p>
							{/if}
							<a href="/projects/{s.project}/versions/{gate[`release-${v.id}`]?.version_id}">Open the review</a>
						</div>
					{/if}
				</div>
			{/if}
			{#if v.released_at && s.can.release && !s.readOnly}
				<!-- D11: taking a release back is always possible, on archived projects too. -->
				<div class="release">
					<button
						type="button"
						class="btn quiet"
						aria-disabled={busy}
						onclick={(e) => {
							// Safari does not focus a clicked button: focus it, so the dialog returns focus here.
							e.currentTarget.focus();
							if (!mutator.busy) openWithdraw(v);
						}}
					>
						Take back from the client<span class="sr-only">{' '}Final {v.number}</span>
					</button>
					<FormMessage message={messages[`release-${v.id}`] ?? ''} />
				</div>
			{/if}
			{#if v.released_at}
				{@const fieldId = `link-${v.id}`}
				<div class="send-link" data-testid="send-link">
					<p class="hint">{NOT_NOTIFIED}</p>
					<div class="link-row">
						<label class="sr-only" for={fieldId}>Link to the client’s files</label>
						<input id={fieldId} class="input" type="text" readonly value={deliveryLink} onfocus={(e) => e.currentTarget.select()} />
						<button type="button" class="btn quiet" onclick={() => copyLink(document.getElementById(fieldId) as HTMLInputElement | null)}>
							Copy link<span class="sr-only">{' '}to the client’s files</span>
						</button>
					</div>
					<p class="sr-only" role="status" aria-live="polite">{copyStatus}</p>
				</div>
			{/if}
		</article>
	{/each}

	{#if s.downloads.length > 0}
		<details class="log">
			<summary>Downloads <span class="num">{s.downloads.length}</span></summary>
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
		</details>
	{/if}

	<ClientSaid
		bind:open={said}
		projectId={s.project}
		subject={saidFor ? { kind: 'version', id: saidFor.versionId, answer: 'approve' } : null}
		invalidate={false}
		onrecorded={(a) => saidSo(!!a.approval)}
	/>
	<Dialog
		open={withdrawing !== null}
		title={withdrawing ? `Take Final ${withdrawing.number} back from the client?` : ''}
		class="withdraw-dialog"
		onOpenChange={(open) => {
			if (!open) closeWithdraw();
		}}
		initialFocus={() => reasonInput}
	>
		{#snippet description()}
			{#if withdrawing}
				{@const n = withdrawing.items.length}
				<p id="withdraw-summary">
					The client no longer sees {n === 1 ? 'this file' : `these ${n} files`} and cannot download {n === 1 ? 'it' : 'them'}. Anything they
					already downloaded stays with them, and a download link issued in the last 5 minutes works until it expires. The files stay as they
					are: you can deliver them again, or start another final.
				</p>
			{/if}
		{/snippet}
		{#if withdrawing}
			<form onsubmit={confirmWithdraw} novalidate>
				<label class="field-label" for="withdraw-reason">Reason</label>
				<textarea
					id="withdraw-reason"
					class="input"
					rows="3"
					bind:value={reason}
					bind:this={reasonInput}
					aria-invalid={reasonProblem ? 'true' : undefined}
					aria-describedby={['withdraw-reason-hint', reasonProblem ? 'withdraw-reason-error' : ''].filter(Boolean).join(' ')}
				></textarea>
				<p id="withdraw-reason-hint" class="muted">The client sees this reason. Up to {MAX_WITHDRAW_REASON} characters.</p>
				{#if reasonProblem}
					<p id="withdraw-reason-error" class="error">{codeText(reasonProblem)}</p>
				{/if}
				<div class="ui-dialog__actions">
					<button type="button" class="btn quiet" onclick={closeWithdraw}>Cancel</button>
					<button type="submit" class="btn">Take back from the client</button>
				</div>
			</form>
		{/if}
	</Dialog>

<style>
	/* Once the files can be released, Release is the main button and adding more is the second. */
	.second :global(.btn:not(.text, .icon)) {
		background: transparent;
		color: var(--text-strong);
		border-color: var(--control-line);
	}
	summary {
		display: flex;
		align-items: center;
		gap: 6px;
		min-height: var(--hit);
		color: var(--text-strong);
		cursor: pointer;
	}
	.start {
		margin-bottom: var(--space-5);
	}
	.version {
		margin: var(--space-4) 0 var(--space-6);
	}
	.head h3 {
		margin: 0;
		font: var(--t-head);
	}
	.state {
		margin: var(--space-1) 0 var(--space-4);
		color: var(--text-2);
	}
	.items {
		list-style: none;
		margin: 0;
		padding: 0;
		border-top: 1px solid var(--border);
	}
	.item {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
		align-items: center;
		justify-content: space-between;
		padding: var(--space-3) 0;
		border-bottom: 1px solid var(--border);
	}
	.item .main {
		flex: 1 1 16rem;
	}
	.item :global(.form-message) {
		flex-basis: 100%;
	}
	.slot {
		margin: 0;
		font: var(--t-strong);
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
	.link-row .input {
		flex: 1 1 14rem;
		min-width: 0;
		min-height: var(--hit);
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
	.state {
		overflow-wrap: anywhere;
	}
	.block {
		display: block;
	}
	#withdraw-reason {
		width: 100%;
		box-sizing: border-box;
	}
	/* The kit's field label (UI audit 23 Dec, nos. 75 and 103). */
	.field-label {
		display: block;
		margin-bottom: var(--space-1);
		color: var(--text-2);
		font: var(--t-label);
	}
	#withdraw-reason-error {
		color: var(--danger);
	}
	@media (max-width: 480px) {
		.item .side,
		.item .side .btn {
			width: 100%;
		}
	}
	.mark {
		display: inline-flex;
		vertical-align: middle;
	}
</style>
