<!--
	Final delivery (D8). Studio: every final version on the Delivery milestone with its masters and
	their check status ("Checked (SHA-256)"), uploading masters into an unreleased version,
	Release to client behind a confirm, and the download log. Client: the released masters with
	Download buttons (a logged POST, then the 5-minute attachment URL) and their size and type;
	before any release, "Your final files will appear here". Only actions the API allows are shown.
	Plan 3B D11: a released final can be taken back with a reason the client reads ("Taken back on
	4 Dec: …", then Release again); a taken-back final stays frozen, and the client sees "Final 1
	was taken back by the studio on 4 Dec: …" under their released finals.
-->
<script lang="ts">
	import { onMount, tick } from 'svelte';
	import { api, postJson, sendJson } from '$lib/api/client';
	import { DOWNLOAD_UNAVAILABLE, clickDownload, saveFromUrl } from '$lib/media/download';
	import { clientNotified, loadReach, loadSending, type Reach, type Sending } from '$lib/notify/sending';
	import { formatInstant } from '$lib/format';
	import { formatBytes } from '$lib/media/format';
	import { codeText } from '$lib/admin/errors';
	import type {
		DownloadLink,
		DownloadLogEntry,
		FinalVersionClient,
		FinalVersionStudio,
		WithdrawnFinalClient
	} from '$lib/media/types';
	import Uploader from '$lib/upload/Uploader.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import ClientSaid from '$lib/said/ClientSaid.svelte';
	import {
		MAX_WITHDRAW_REASON,
		downloadPath,
		finalStatusText,
		kindLabel,
		releaseBlocker,
		takenBackDay,
		withdrawReasonProblem
	} from './files';
	import { hasOpenFinal } from './versions';
	import SlotNameEditor from './SlotNameEditor.svelte';

	type StudioProps = {
		side: 'studio';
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
		};
		/** The delivery milestone's item names (numbering and clashes of new master names). */
		slotNames: string[];
	};
	type ClientProps = {
		side: 'client';
		project: string;
		finals: FinalVersionClient[];
		/** Finals the studio took back and has not released again (with the reason). */
		withdrawn: WithdrawnFinalClient[];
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
		let unavailable: string | null = null;
		const result = await mutator.run<DownloadLink>(() => api(fetch, downloadPath(props.project, fileId), { method: 'POST' }), {
			// The studio's download log changes with every link issued; the client's page does not.
			invalidate: props.side === 'studio',
			onOk: async (link) => {
				// CLIENT-10: probed first, then saved as an attachment; the page never navigates away.
				if (link?.url && (await saveFromUrl(link.url, { fetch, open: clickDownload })) === 'unavailable')
					unavailable = key;
			}
		});
		messages[key] = unavailable === key ? DOWNLOAD_UNAVAILABLE : messageOf(result);
		unavailable = null;
	}

	// What the studio reads about telling the client follows the sending configuration (STUDIO-3).
	let sending = $state<Sending | null>(null);
	let reach = $state<Reach | null>(null);
	async function loadTold() {
		sending = await loadSending();
		if (props.side === 'studio') reach = await loadReach(props.project);
	}
	onMount(loadTold);
	const NOT_NOTIFIED = $derived(clientNotified(sending, reach));

	async function release(v: FinalVersionStudio, key: string) {
		messages[key] = '';
		const again = !!v.withdrawn_at;
		// The question says how the client is told: never before that is known.
		await loadTold();
		const ok = await confirmAction({
			title: again ? 'Release these masters to the client again?' : 'Release these masters to the client?',
			body: `The client can then download the unwatermarked originals of ${v.items.length === 1 ? 'this file' : `these ${v.items.length} files`}, under these names (never the files’ own names):`,
			items: v.items.map((i) => i.slot_name),
			itemsLabel: 'What the client will see:',
			after: `You can take a release back later; anything the client already downloaded stays with them. Released masters cannot be changed. Each download is logged. ${NOT_NOTIFIED}`,
			confirmLabel: again ? 'Release again' : 'Release to client'
		});
		if (!ok) return;
		await releaseNow(v, key, again);
	}

	async function releaseNow(v: FinalVersionStudio, key: string, again: boolean) {
		gate[key] = null;
		const result = await mutator.run(
			() => api(fetch, `/api/projects/${encodeURIComponent(props.project)}/versions/${encodeURIComponent(v.id)}/release`, { method: 'POST' }),
			{ done: `${again ? 'Released to the client again' : 'Released to the client'}. ${NOT_NOTIFIED}` }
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
				? 'The client has not confirmed a plan yet. Confirm it with them (or record their confirmation) before releasing.'
				: messageOf(result, { confirmed: true });
	}

	// ---- The release gate (Plan 4 D23): the review whose approval releases, per final. ----
	type FinalReviewRef = { milestone_id: string; milestone_name: string; version_id: string; client_number: number };
	let gate = $state<Record<string, FinalReviewRef | null>>({});

	/** "Client said…" about the review the gate names; once the approval is recorded the files go. */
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
				postJson(fetch, `/api/projects/${encodeURIComponent(props.project)}/versions/${encodeURIComponent(v.id)}/withdraw`, {
					reason: text
				}),
			{ done: `Final version ${v.number} taken back from the client.` }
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
		if (result.status !== 'ok') return;
		// The file chooser opens by itself: one press from "Add final files" to choosing them.
		await tick();
		document.querySelector<HTMLInputElement>('[data-testid="final-version"] .upload input[type="file"]')?.click();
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
	<!-- A taken-back final stays frozen, so it does not keep another one from being started. -->
	{@const open = hasOpenFinal(s.finals)}
	{#if s.can.upload && !s.archived && !s.readOnly && !open}
		<div class="start">
			{#if s.deliveryMilestone}
				<button class="btn" type="button" aria-disabled={busy} onclick={() => startFinal(s.deliveryMilestone!.id)}>
					{s.finals.length === 0 ? 'Add final files' : 'Add other final files'}
				</button>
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
		<!-- Released once (even if taken back since): frozen, never changed or deleted. -->
		{@const editable = !v.ever_released && s.can.upload && !s.archived && !s.readOnly}
		<article class="card version" data-testid="final-version" aria-labelledby="v-{v.id}">
			<header class="head">
				<h2 id="v-{v.id}" data-focus-title>
					Final version {v.number}{#if v.label}: {v.label}{/if}
				</h2>
				<p class="state">
					{#if v.released_at}
						<span aria-hidden="true">✓</span> Released to the client {formatInstant(v.released_at)}
						{#if v.client_number}(the client sees "Final {v.client_number}"){/if}
					{:else if v.withdrawn_at}
						<span data-testid="withdrawn-line">
							<span aria-hidden="true">↩</span> Taken back on {takenBackDay(v.withdrawn_at)}{#if v.withdraw_reason}: {v.withdraw_reason}{/if}
						</span>
						<span class="block muted"
							>The client no longer sees these files{#if v.client_number}{' '}(they were "Final {v.client_number}"){/if}.</span
						>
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
				<div class="upload" class:second={!blocker}>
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
							{v.withdrawn_at ? 'Release again' : 'Release to client'}
						</button>
					{/if}
					{#if !v.ever_released}
						<!-- P-2: a mistaken final version (empty, or with the wrong masters) can go. -->
						<button type="button" class="link-button danger-link" aria-disabled={busy} onclick={() => deleteFinal(v, `release-${v.id}`)} data-testid="delete-final">
							Delete final version {v.number}
						</button>
					{/if}
					<FormMessage message={messages[`release-${v.id}`] ?? ''} />
					{#if gate[`release-${v.id}`]}
						<div class="gate" data-testid="release-gate">
							{#if s.can.record}
								<button type="button" class="btn secondary" aria-disabled={busy} onclick={() => recordThenRelease(v, `release-${v.id}`)}>
									Client said…
								</button>
								<p class="hint">If they approved outside the portal, record it with how and when; then the files are released.</p>
							{:else}
								<p class="hint">A Lead can record the client's approval if they gave it outside the portal.</p>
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
						class="btn secondary"
						aria-disabled={busy}
						onclick={(e) => {
							// Safari does not focus a clicked button: focus it, so the dialog returns focus here.
							e.currentTarget.focus();
							if (!mutator.busy) openWithdraw(v);
						}}
					>
						Take back from the client<span class="sr-only">{' '}final version {v.number}</span>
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
						<input id={fieldId} class="input" type="text" readonly value={deliveryLink} onfocus={(e) => e.currentTarget.select()} />
						<button type="button" class="btn secondary small" onclick={() => copyLink(document.getElementById(fieldId) as HTMLInputElement | null)}>
							Copy link<span class="sr-only">{' '}to the client’s Final delivery page</span>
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
	{#if c.withdrawn.length > 0}
		<ul class="withdrawn" aria-label="Finals taken back">
			{#each c.withdrawn as w (`${w.client_number}-${w.withdrawn_at}`)}
				<li data-testid="withdrawn-final">
					Final {w.client_number}{#if w.label}{' '}({w.label}){/if} was taken back by the studio on {takenBackDay(w.withdrawn_at)}: {w.reason}
				</li>
			{/each}
		</ul>
	{/if}
{/if}

{#if props.side === 'studio'}
	<ClientSaid
		bind:open={said}
		projectId={props.project}
		subject={saidFor ? { kind: 'version', id: saidFor.versionId, answer: 'approve' } : null}
		invalidate={false}
		onrecorded={(a) => saidSo(!!a.approval)}
	/>
	<Dialog
		open={withdrawing !== null}
		title={withdrawing ? `Take final version ${withdrawing.number} back from the client?` : ''}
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
					already downloaded stays with them, and a download link issued in the last 5 minutes works until it expires. The masters stay as they
					are: you can release this version again, or start another final version.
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
					<button type="button" class="btn secondary" onclick={closeWithdraw}>Cancel</button>
					<button type="submit" class="btn">Take back from the client</button>
				</div>
			</form>
		{/if}
	</Dialog>
{/if}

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
		margin-bottom: var(--space-5);
	}
	.head h2 {
		margin: 0;
		font-size: 17px;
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
		font-size: 15px;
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
		font-size: 17px;
	}
	.state {
		overflow-wrap: anywhere;
	}
	.block {
		display: block;
	}
	.withdrawn {
		list-style: none;
		margin: var(--space-4) 0 0;
		padding: 0;
		display: grid;
		gap: var(--space-2);
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
	#withdraw-reason {
		width: 100%;
		box-sizing: border-box;
	}
	.field-label {
		display: block;
		margin-bottom: var(--space-1);
		font-weight: 600;
	}
	#withdraw-reason-error {
		color: var(--danger);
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
