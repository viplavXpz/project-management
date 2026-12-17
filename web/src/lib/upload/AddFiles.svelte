<!--
	"Add files": the one way to put files into a milestone's next draft, from any page.

	  <AddFiles project={id} milestoneId={m.id} milestoneName={m.name} main />
	  <AddFiles project={id} fromVersionId={vid} milestoneName="Hero film" fixes={fixes} />   (My work)
	  <AddFiles project={id} milestoneId={m.id} milestoneName={m.name} replace={{ id: slot.id, name: slot.name }} label="Replace" />

	What happens: the button opens the file chooser at once (a drop works on it too). Then one
	sheet: each file becomes a new item with a neutral name ("Item 1", never the file's name,
	which can carry artists' names) or replaces an item the milestone already has; and, when the
	caller knows open comments (`fixes`), "Which comments does this fix?" with only the ones marked
	Done ticked. The button names the result ("Add Draft 2, 1 of 8 fixed"). Confirming closes the
	sheet and uploads in the background: the draft is the milestone's never-shared one or a new
	one that starts with the items of the version before it, and progress, pause, resume and a
	failed file are shown right here. The draft is not offered for sharing until every file has
	arrived (`uploadActivity`). The uploads keep going while the page is open; closing the tab
	asks first and a half-sent file is resumed from "Unfinished uploads".

	Props: `milestoneId` or `fromVersionId` (any version of the milestone: My work only knows the
	link of a comment), `milestoneName` (words), `label` (default "Upload"), `main` (the orange
	button; only one per view), `replace`, `fixes` (`FixOption[]`), `disabled`, `onadded`.
-->
<script lang="ts" module>
	import type { Uploader as HeldUploader } from './client.svelte';
	import { createHandoff } from './handoff';
	import { uploadActivity as activity } from './activity.svelte';

	/** One draft's files on their way, with their uploader. */
	interface Batch {
		uploader: HeldUploader;
		versionId: string;
		draft: string;
		files: number;
		arrived: number;
		told: boolean;
	}

	/** Every AddFiles' uploads, by milestone: what no AddFiles takes is ended and forgotten. */
	const uploadSeats = createHandoff<Batch>((left) => {
		for (const b of left) {
			b.uploader.destroy();
			activity.clear(b.versionId);
		}
	});
</script>

<script lang="ts">
	import { onDestroy, tick, untrack } from 'svelte';
	import { beforeNavigate, invalidateAll } from '$app/navigation';
	import { page } from '$app/state';
	import { api, postJson, sendJson } from '$lib/api/client';
	import type { components } from '$lib/api/schema';
	import { errorText } from '$lib/admin/errors';
	import { formatBytes } from '$lib/media/format';
	import type { SlotView, VersionStudio } from '$lib/media/types';
	import Dialog from '$lib/ui/Dialog.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import { UPLOAD } from '$lib/ui/icons';
	import { NETWORK_ERROR, useMutator } from '$lib/ui/mutate.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { uploadActivity } from './activity.svelte';
	import {
		addLabel,
		allTickable,
		defaultTargets,
		defaultTicks,
		draftName,
		pendingItems,
		pickDraft,
		progressSentence,
		targetProblems,
		type FileTarget,
		type FixOption
	} from './add-files';
	import { createUploader, type Uploader, type UploadItem } from './client.svelte';
	import { guardNavigation } from './leave';
	import { acceptFor } from './plan';
	import UploadList from './UploadList.svelte';

	let {
		project,
		milestoneId = null,
		fromVersionId = null,
		milestoneName,
		label = 'Upload',
		main = false,
		small = false,
		bare = false,
		replace = null,
		fixes: given,
		disabled: given_disabled = false,
		onadded
	}: {
		project: string;
		milestoneId?: string | null;
		fromVersionId?: string | null;
		milestoneName: string;
		label?: string;
		main?: boolean;
		/** A small button, for a line under a row. */
		small?: boolean;
		/** Without its own button: the page opens the chooser with `choose()` (the review room's bar). */
		bare?: boolean;
		replace?: { id: string; name: string } | null;
		/** Left out, the sheet asks the server for the milestone's open client comments. */
		fixes?: FixOption[];
		disabled?: boolean;
		onadded?: (info: { versionId: string; files: number }) => void;
	} = $props();

	// UX 10.10: in "Preview as" the button looks unavailable before anyone presses it (the server
	// refuses the upload anyway).
	const disabled = $derived(given_disabled || !!page.data.me?.preview_of);
	const mutator = useMutator();
	const uid = `add-${Math.random().toString(36).slice(2, 8)}`;
	const accept = acceptFor('review');

	// The item a file replaces: the prop, or one given to `choose()` (a Replace button elsewhere).
	// svelte-ignore state_referenced_locally
	let target = $state<{ id: string; name: string } | null>(replace);
	$effect(() => {
		target = replace;
	});
	let input: HTMLInputElement | undefined = $state();
	let button: HTMLButtonElement | undefined = $state();
	let open = $state(false);
	let loading = $state(false);
	let starting = $state(false);
	let error = $state('');
	let chosen = $state<File[]>([]);
	let targets = $state<FileTarget[]>([]);
	let problems = $state<(string | null)[]>([]);
	let ticks = $state<string[]>([]);
	let found = $state<FixOption[]>([]);
	const fixes = $derived(given ?? found);
	let slots = $state<SlotView[]>([]);
	let mid = $state<string | null>(null);
	let draft = $state<VersionStudio | null>(null);
	let nextNumber = $state(1);
	let source = $state<VersionStudio | null>(null);
	/** The draft whose share is waiting to go out, when that is why these files start a new one. */
	let waiting = $state('');
	let dragging = $state(false);

	let batches = $state<Batch[]>([]);
	// The milestone's uploads stay with whichever AddFiles of it is on the page: the versions page
	// draws a milestone's button elsewhere once its first draft exists, and that must not end the
	// files still on their way (./handoff.ts).
	const seat = uploadSeats.join(untrack(() => `${project}|${milestoneId ?? ''}|${fromVersionId ?? ''}|${replace?.id ?? ''}`), (taken) => {
		batches.push(...taken);
	});

	const title = $derived(draft ? draftName(draft.number) : draftName(nextNumber));
	const total = $derived(fixes.length);
	const resultLabel = $derived(addLabel(title, ticks.length, total));
	const heldNames = $derived(slots.map((s) => s.name));
	const anyBusy = $derived(batches.some((b) => b.uploader.busy));

	// Handed on, not ended: the uploads end only when no AddFiles of the milestone takes them.
	onDestroy(() => seat.leave(batches));
	beforeNavigate((nav) => guardNavigation(nav, anyBusy));
	$effect(() => {
		if (!anyBusy) return;
		const warn = (e: BeforeUnloadEvent) => {
			e.preventDefault();
			e.returnValue = '';
		};
		window.addEventListener('beforeunload', warn);
		return () => window.removeEventListener('beforeunload', warn);
	});

	// The card's own line: "Draft 2 is uploading, 34%", and the share block (uploadActivity).
	function pendingOf(b: Batch): UploadItem[] {
		return pendingItems(b.uploader.items);
	}
	function percentOf(b: Batch): number {
		const size = b.uploader.items.reduce((n, i) => n + i.size, 0);
		const sent = b.uploader.items.reduce((n, i) => n + (i.state === 'processing' || i.state === 'ready' ? i.size : i.sent), 0);
		return size > 0 ? Math.min(100, Math.floor((sent / size) * 100)) : 0;
	}
	$effect(() => {
		for (const b of batches) {
			const pending = pendingOf(b);
			uploadActivity.set(b.versionId, pending.length, percentOf(b), progressSentence(b.draft, pending.length, percentOf(b)));
		}
	});

	function press() {
		if (disabled) return;
		target = replace;
		input?.click();
	}

	/** Open the chooser from outside (a Replace button in a side panel): the page keeps this component alive, so the upload survives the panel closing. */
	export function choose(item: { id: string; name: string } | null = replace) {
		if (disabled) return;
		target = item;
		input?.click();
	}

	async function picked(files: FileList | File[] | null | undefined) {
		const list = files ? [...files] : [];
		if (input) input.value = '';
		if (list.length === 0) return;
		chosen = target ? [list[0]] : list;
		error = '';
		open = true;
		loading = true;
		await prepare();
		loading = false;
		targets = defaultTargets(chosen, slots, target ? { id: target.id, name: target.name } : null);
		problems = targets.map(() => null);
		ticks = defaultTicks(fixes);
		await tick();
	}

	/** Who the files go to: the milestone, its items, its draft (or the number the next one gets). */
	async function prepare() {
		try {
			const res = await api(fetch, `/api/projects/${encodeURIComponent(project)}/versions`);
			if (!res.ok) {
				error = await errorText(res);
				return;
			}
			const versions = (await res.json()) as VersionStudio[];
			mid = milestoneId ?? versions.find((v) => v.id === fromVersionId)?.milestone_id ?? null;
			if (!mid) {
				error = 'This milestone could not be found. Reload the page and try again.';
				return;
			}
			const mine = versions.filter((v) => v.milestone_id === mid && v.kind === 'review').sort((a, b) => b.number - a.number);
			// A draft whose share waits takes no files (the server refuses them): they start the next draft.
			const pick = pickDraft(mine);
			draft = pick.draft;
			source = pick.source;
			nextNumber = pick.nextNumber;
			waiting = pick.waiting ? draftName(pick.waiting.number) : '';
			const s = await api(fetch, `/api/projects/${encodeURIComponent(project)}/milestones/${encodeURIComponent(mid)}/slots`);
			slots = s.ok ? ((await s.json()) as SlotView[]) : [];
			found = [];
			const latest = mine.find((v) => v.visibility === 'shared');
			if (!given && latest && !target) {
				const c = await api(fetch, `/api/projects/${encodeURIComponent(project)}/versions/${latest.id}/comments`);
				if (c.ok) {
					found = ((await c.json()) as components['schemas']['CommentsStudio']).comments
						.filter((x) => x.side === 'client' && ['open', 'in_progress', 'reopened'].includes(x.status))
						.map((x) => ({ id: x.id, number: x.number, body: x.body, done: !!x.done }));
				}
			}
		} catch {
			error = NETWORK_ERROR;
		}
	}

	function setKind(i: number, value: string) {
		targets[i] = value === '__new__' ? { kind: 'new', name: '' } : { kind: 'replace', slotId: value, slotName: slots.find((s) => s.id === value)?.name ?? '' };
		if (value === '__new__') {
			// Next neutral name not used in this sheet.
			const used = targets.flatMap((t) => (t.kind === 'new' ? [t.name.trim().toLowerCase()] : []));
			let n = 1;
			while (used.includes(`item ${n}`) || heldNames.some((h) => h.toLowerCase() === `item ${n}`)) n++;
			targets[i] = { kind: 'new', name: `Item ${n}` };
		}
		problems = targets.map(() => null);
	}

	function toggleTick(id: string, on: boolean) {
		ticks = on ? [...ticks, id] : ticks.filter((t) => t !== id);
	}

	async function ensureDraft(): Promise<VersionStudio | { error: string }> {
		if (draft) return draft;
		const body: Record<string, unknown> = { milestone_id: mid, kind: 'review' };
		if (source) body.copy_items_from = source.id;
		try {
			const res = await postJson(fetch, `/api/projects/${encodeURIComponent(project)}/versions`, body);
			if (!res.ok) return { error: await errorText(res) };
			return (await res.json()) as VersionStudio;
		} catch {
			return { error: NETWORK_ERROR };
		}
	}

	async function start() {
		if (starting || loading) return;
		problems = targetProblems(targets, target ? [] : heldNames);
		const first = problems.findIndex((p) => p !== null);
		if (first >= 0) {
			await tick();
			document.getElementById(`${uid}-target-${first}`)?.focus();
			return;
		}
		starting = true;
		error = '';
		const made = await ensureDraft();
		if ('error' in made) {
			error = made.error;
			starting = false;
			return;
		}
		const versionId = made.id;
		const name = draftName(made.number);
		// The ticks first: a refusal is said, the files go on.
		let tickError = '';
		for (const id of ticks) {
			try {
				const r = await sendJson(fetch, 'PUT', `/api/projects/${encodeURIComponent(project)}/versions/${versionId}/addresses/${id}`);
				if (!r.ok && !tickError) tickError = await errorText(r);
			} catch {
				tickError = NETWORK_ERROR;
			}
		}
		const list = chosen;
		const picks = targets;
		open = false;
		starting = false;
		// New items share one uploader (one at a time); each replaced item has its own.
		const newFiles: File[] = [];
		const newNames: string[] = [];
		const replaced: { file: File; slotId: string }[] = [];
		list.forEach((f, i) => {
			const t = picks[i];
			if (t.kind === 'new') {
				newFiles.push(f);
				newNames.push(t.name.trim());
			} else replaced.push({ file: f, slotId: t.slotId });
		});
		const batch = (files: number, uploaderFor: (onUploaded: () => void) => Uploader) => {
			const b: Batch = { uploader: null as unknown as Uploader, versionId, draft: name, files, arrived: 0, told: false };
			const onUploaded = () => {
				const live = batches.find((x) => x.versionId === versionId && x.uploader === b.uploader);
				if (!live) return;
				live.arrived += 1;
				if (live.arrived >= live.files && !live.told) {
					live.told = true;
					toast(`${name} has all its files`);
					void invalidateAll();
				}
			};
			b.uploader = uploaderFor(onUploaded);
			batches.push(b);
			return batches[batches.length - 1];
		};
		if (newFiles.length) {
			const b = batch(newFiles.length, (onUploaded) =>
				untrack(() => createUploader({ project, purpose: 'review', versionId, mutator, onUploaded }))
			);
			b.uploader.add(newFiles, { names: newNames });
		}
		for (const r of replaced) {
			const b = batch(1, (onUploaded) =>
				untrack(() => createUploader({ project, purpose: 'review', versionId, slot: { id: r.slotId }, mutator, onUploaded }))
			);
			b.uploader.add([r.file]);
		}
		onadded?.({ versionId, files: list.length });
		if (tickError) toast(`The files are on their way, but not every comment could be ticked: ${tickError}`, 'warning', 8000);
		await invalidateAll();
		await tick();
		button?.focus();
	}

	function onDrop(e: DragEvent) {
		e.preventDefault();
		dragging = false;
		if (!disabled) void picked(e.dataTransfer?.files);
	}

	const live = $derived(
		batches
			.filter((b) => pendingOf(b).length > 0)
			.map((b) => progressSentence(b.draft, pendingOf(b).length, percentOf(b)))[0] ?? ''
	);
</script>

<div
	class="add-files"
	class:busy={batches.some((b) => b.uploader.items.length > 0)}
	class:dragging
	role="group"
	aria-label={`Add files to ${milestoneName}`}
	ondragover={(e) => {
		if (!disabled) {
			e.preventDefault();
			dragging = true;
		}
	}}
	ondragleave={() => (dragging = false)}
	ondrop={onDrop}
>
	{#if !bare}<button
		type="button"
		class={main ? 'btn' : small ? 'btn quiet small' : 'btn quiet'}
		bind:this={button}
		aria-disabled={disabled ? 'true' : undefined}
		title={page.data.me?.preview_of ? 'You’re previewing: nothing can be uploaded' : undefined}
		onclick={press}
		data-testid="add-files"
		data-guide={given ? 'upload-fix' : 'add-files'}
	>
		<Icon path={UPLOAD} />{label}<span class="sr-only"> to {milestoneName}</span>
	</button>{/if}
	<input bind:this={input} type="file" multiple {accept} hidden data-testid="add-files-input" onchange={(e) => picked(e.currentTarget.files)} />
	{#if live}
		<!-- Read out, not shown: the upload rows below show the same progress. -->
		<p class="progress sr-only" role="status" data-testid="add-files-progress">{live}</p>
	{/if}
	{#each batches as b (b.uploader)}
		{#if b.uploader.items.length > 0}
			<div class="list" data-testid="add-files-list">
				<UploadList uploader={b.uploader} level={4} fallback={() => button} />
			</div>
		{/if}
	{/each}
	<p class="sr-only" role="status" aria-live="polite">{batches.map((b) => b.uploader.announcement).find((a) => a) ?? ''}</p>
</div>

<Dialog bind:open title={target ? `Replace ${target.name}` : `Add to ${milestoneName}`} size="lg" dismissible={!starting}>
	<form
		class="sheet"
		onsubmit={(e) => {
			e.preventDefault();
			void start();
		}}
		novalidate
		data-testid="add-files-sheet"
	>
		{#if loading}
			<p class="muted" role="status">Looking at {milestoneName}</p>
		{:else}
			{#if waiting}
				<p class="muted" data-testid="add-files-waiting">{waiting} goes to the client in a few minutes and can’t change now, so these files start {title}.</p>
			{/if}
			<ul class="files">
				{#each chosen as file, i (i)}
					{@const t = targets[i]}
					{#if t}
						<li>
							<p class="file"><span class="fname">{file.name}</span> <span class="muted num">{formatBytes(file.size)}</span></p>
							{#if target}
								<p class="to">Replaces {target.name}</p>
							{:else}
								<div class="to">
									<div data-testid="file-target">
										<Select
											id="{uid}-target-{i}"
											label={`What ${file.name} becomes`}
											value={t.kind === 'new' ? '__new__' : t.slotId}
											options={[{ value: '__new__', label: 'A new item' }, ...slots.map((s) => ({ value: s.id, label: `Replaces ${s.name}` }))]}
											onValueChange={(v) => setKind(i, v)}
										/>
									</div>
									{#if t.kind === 'new'}
										<input
											class="input"
											type="text"
											maxlength="81"
											autocomplete="off"
											aria-label={`Item name for ${file.name}`}
											aria-invalid={problems[i] ? 'true' : undefined}
											bind:value={t.name}
											data-testid="item-name-input"
										/>
									{/if}
								</div>
								<FormMessage message={problems[i] ?? ''} />
							{/if}
						</li>
					{/if}
				{/each}
			</ul>
			{#if fixes.length > 0}
				<fieldset class="fixes">
					<legend>Which comments does this fix?</legend>
					<button type="button" class="btn quiet small" onclick={() => (ticks = allTickable(fixes))} data-testid="tick-all">Tick all</button>
					<ul>
						{#each fixes as f (f.id)}
							<li>
								<label>
									<input
										type="checkbox"
										checked={ticks.includes(f.id)}
										disabled={f.waiting}
										onchange={(e) => toggleTick(f.id, e.currentTarget.checked)}
									/>
									<span class="body">{f.number ? `#${f.number} ` : ''}{f.body || 'No text'}</span>
									{#if f.waiting}<span class="muted tag">waiting for an extra round</span>
									{:else if f.done}<span class="muted tag">Done</span>{/if}
								</label>
							</li>
						{/each}
					</ul>
				</fieldset>
			{/if}
		{/if}
		<FormMessage message={error} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (open = false)}>Cancel</button>
			<button type="submit" class="btn" aria-disabled={loading || starting || !!error && !draft && !mid} data-testid="add-files-start">
				{starting ? 'Adding' : resultLabel}
			</button>
		</div>
	</form>
</Dialog>

<style>
	.add-files {
		display: grid;
		gap: var(--space-3);
		justify-items: start;
		min-width: 0;
	}
	.add-files.dragging {
		outline: 2px solid var(--focus);
		outline-offset: 4px;
	}
	.progress {
		margin: 0;
		font: var(--t-label);
		color: var(--text);
	}
	.list {
		width: min(100%, 36rem);
	}
	.sheet {
		display: grid;
		gap: var(--space-5);
		min-width: 0;
	}
	.files {
		display: grid;
		gap: var(--space-4);
		list-style: none;
		margin: 0;
		padding: 0;
	}
	.file {
		margin: 0;
		overflow-wrap: anywhere;
	}
	.fname {
		color: var(--text-strong);
	}
	.to {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin: var(--space-2) 0 0;
	}
	.to .input,
	.to > div {
		flex: 1 1 12rem;
		min-width: 0;
		width: auto;
	}
	.fixes {
		border: 0;
		padding: 0;
		margin: 0;
		display: grid;
		gap: var(--space-2);
		justify-items: start;
	}
	.fixes legend {
		font: var(--t-strong);
		color: var(--text-strong);
		padding: 0;
		margin-bottom: var(--space-2);
	}
	.fixes ul {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-1);
		width: 100%;
	}
	.fixes label {
		display: flex;
		gap: var(--space-3);
		align-items: flex-start;
		min-height: var(--hit);
		padding: var(--space-2) 0;
	}
	.fixes input {
		width: 22px;
		height: 22px;
		flex: none;
		margin-top: 1px;
	}
	.fixes .body {
		overflow-wrap: anywhere;
		white-space: pre-wrap;
	}
	.fixes .tag {
		margin-left: auto;
		flex: none;
	}
	/* With uploads showing, the panel takes a whole row of a header that lines it up beside a
	   title, instead of squeezing the list into the right-hand corner. */
	.add-files.busy {
		flex: 1 1 100%;
	}
</style>
