<!--
	"Client said…": write down what a client answered on a call, in a meeting, by email or on
	WhatsApp. One sheet everywhere: home rows, project page, review room.

	```svelte
	<ClientSaid bind:open projectId={id} subject={{ kind: 'version', id: versionId }} />
	```

	It reads what can be recorded now by itself (`GET …/overview`), offers only that, and sends one
	`POST …/record`: plan, dates, comments and approval in the right order, all or nothing. Pasted
	comments are first written as logged comments of the version; when the recording is then refused
	or given up, they are taken away again. Recorded decisions cannot be undone, so the sheet says
	what each answer does, names the result on the button, and never preselects how they told you.
-->
<script lang="ts">
	import { tick, untrack } from 'svelte';
	import { goto } from '$app/navigation';
	import { page } from '$app/state';
	import { api, sendJson } from '$lib/api/client';
	import { newIdempotencyKey } from '$lib/api/idempotency';
	import { addYears } from '$lib/format';
	import type { components } from '$lib/api/schema';
	import { checkedLine, type RoundPanelStudio } from '$lib/review/dialogs';
	import { MAX_BODY } from '$lib/review/composer-rules';
	import { recordNotice } from '$lib/review/round-lines';
	import type { CommentStudio } from '$lib/review/types';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Select from '$lib/ui/Select.svelte';
	import type { Option } from '$lib/ui/types';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { confirmAction, confirmState } from '$lib/ui/confirm.svelte';
	import { createMutator, messageOf, NETWORK_ERROR } from '$lib/ui/mutate.svelte';
	import AgreedFields from './AgreedFields.svelte';
	import Permanent from './Permanent.svelte';
	import { projectCaps } from '$lib/project/versions';
	import {
		choicesOf,
		recordLabel,
		recordedText,
		splitPaste,
		subjectKey,
		toggleChoice,
		type Choice,
		type Line,
		type Overview,
		type Subject
	} from './said';

	type S = components['schemas'];

	let { open = $bindable(false), projectId, subject = null, invalidate = true, onrecorded }: {
		open?: boolean;
		projectId: string;
		/** What the pressed row or page is about: its answers come first. */
		subject?: Subject | null;
		/** Reload the page's data afterwards. The review room turns it off and refreshes itself. */
		invalidate?: boolean;
		onrecorded?: (answer: S['RecordedAnswer']) => void;
	} = $props();

	const uid = $props.id();
	const mutator = createMutator();

	// ---- what can be recorded
	let overview = $state<Overview | null>(null);
	let planVersion = $state<number | undefined>();
	let failed = $state(false);
	let ticked = $state<string[]>([]);
	let showAll = $state(false);
	let message = $state('');
	let agreedTouched = $state(false);
	let agreement = $state<ReturnType<typeof AgreedFields>>();
	let round = 0;

	const base = $derived(`/api/projects/${encodeURIComponent(projectId)}`);
	// The project's own rights (D1, D2), not the whole role's.
	const caps = $derived(projectCaps(page.data.me as { studio_caps?: string[]; project_caps?: Record<string, string[]> } | undefined, projectId));
	const choices = $derived(
		overview ? choicesOf(overview, { record: caps.has('client_decision.record'), sendPlan: caps.has('plan.send') }, planVersion) : []
	);
	const first = $derived(subject ? choices.filter((c) => c.subject === subjectKey(subject)) : []);
	const rest = $derived(first.length > 0 ? choices.filter((c) => !first.includes(c)) : []);
	const main = $derived(first.length > 0 ? first : choices);
	const chosen = $derived(choices.filter((c) => ticked.includes(c.key)));
	const changes = $derived(chosen.find((c) => c.kind === 'changes') ?? null);
	const approval = $derived(chosen.find((c) => c.kind === 'approve') ?? null);
	const client = $derived(overview?.project.client_company_name ?? 'The client');
	/** UX 10.3: "No" to the plan records nothing; the plan opens for changes afterwards. */
	const planNo = $derived(chosen.some((c) => c.kind === 'plan_no'));
	const toRecord = $derived(chosen.filter((c) => c.kind !== 'plan_no'));
	/** UX 10.3: one question per group (yes or no, approved or changes), answered with radio buttons. */
	function questionsOf(list: Choice[]): { group: string; question: string; options: Choice[] }[] {
		const out: { group: string; question: string; options: Choice[] }[] = [];
		for (const c of list) {
			const g = out.find((q) => q.group === c.group);
			if (g) g.options.push(c);
			else out.push({ group: c.group, question: questionOf(c), options: [c] });
		}
		return out;
	}
	function questionOf(c: Choice): string {
		if (c.kind === 'plan' || c.kind === 'plan_no') return 'The plan';
		if (c.kind === 'date') return 'The date change';
		return c.label.replace(/^(Approved|Changes to) /, '');
	}
	/** Where "Tick what they said." stands: beside the questions, not under the note. */
	let choiceError = $state('');
	/** No reader is told twice that the client sees what is recorded (UX 10.8). */
	const nobodySignsIn = $derived(!!overview && overview.waiting.length > 0 && overview.waiting.every((w) => w.client_can_answer === false));

	async function get<T>(path: string): Promise<T> {
		const res = await api(fetch, `${base}${path}`);
		if (!res.ok) throw new Error(String(res.status));
		return (await res.json()) as T;
	}

	async function load() {
		const mine = ++round;
		failed = false;
		try {
			const [o, plan] = await Promise.all([get<Overview>('/overview'), get<S['PlanStudioView']>('/plan')]);
			if (mine !== round) return;
			overview = o;
			planVersion = plan.snapshot?.version;
			ticked = ticked.filter((k) => choices.some((c) => c.key === k));
		} catch {
			if (mine === round) failed = true;
		}
	}

	$effect(() => {
		if (!open) return;
		untrack(() => {
			overview = null;
			ticked = [];
			showAll = false;
			message = '';
			details = null;
			unsent = [];
			lines = [];
			paste = '';
			about = '';
			posted = [];
			checks = {};
			approved = {};
			void load().then(() => {
				void focusFirst();
				// The row was about one thing with one possible answer, or said which answer it is.
				if (ticked.length > 0) return;
				const want = subject?.kind === 'version' && subject.answer ? `${subjectKey(subject)}:${subject.answer}` : null;
				const only = want ? first.find((c) => c.key === want) : first.length === 1 ? first[0] : undefined;
				if (only) ticked = [only.key];
			});
		});
	});

	async function focusFirst() {
		await tick();
		document.querySelector<HTMLElement>('.said .choice input')?.focus();
	}

	// ---- the version's comments
	interface Details {
		versionId: string;
		panel: RoundPanelStudio;
		items: { id: string; name: string }[];
		comments: Map<string, CommentStudio>;
	}
	let details = $state.raw<Details | null>(null);
	let unsent = $state<{ name: string; count: number }[]>([]);
	let lines = $state<Line[]>([]);
	let paste = $state('');
	/** The item new lines are about; '' is the whole version. */
	let about = $state('');
	/** The client's checks of fixes and approved items, recorded with the comments. */
	let checks = $state<Record<string, boolean>>({});
	let approved = $state<Record<string, boolean>>({});
	let nextLine = 1;

	async function loadVersion(versionId: string) {
		try {
			const [panel, version, comments] = await Promise.all([
				get<RoundPanelStudio>(`/versions/${versionId}/round`),
				get<S['VersionStudio']>(`/versions/${versionId}`),
				get<S['CommentsStudio']>(`/versions/${versionId}/comments`)
			]);
			details = {
				versionId,
				panel,
				items: version.items.map((i) => ({ id: i.id, name: i.slot_name })),
				comments: new Map(comments.comments.map((c) => [c.id, c]))
			};
		} catch {
			message = NETWORK_ERROR;
		}
	}
	const versionOf = $derived(changes?.versionId ?? approval?.versionId ?? null);
	$effect(() => {
		const id = versionOf;
		if (id && details?.versionId !== id) void untrack(() => loadVersion(id));
	});
	$effect(() => {
		const id = approval?.versionId;
		if (!id) {
			unsent = [];
			return;
		}
		void get<{ not_sent: { name: string; count: number }[] }>(`/versions/${id}/approval-check`).then(
			(r) => (unsent = r.not_sent),
			() => (unsent = [])
		);
	});

	const forChanges = $derived(changes && details?.versionId === changes.versionId ? details : null);
	const forApproval = $derived(approval && details?.versionId === approval.versionId ? details : null);
	/** Noted in the review room earlier and not recorded: the recording takes them all. */
	const noted = $derived((forChanges?.panel.logged ?? []).filter((id) => !posted.some((p) => p.id === id)));
	const checkable = $derived(forChanges?.panel.checkable ?? []);
	const approvable = $derived(
		forChanges && forChanges.items.length > 1 ? forChanges.items.filter((i) => !forChanges.panel.approved_items.includes(i.id)) : []
	);
	const on = $derived(lines.filter((l) => l.on && l.text.trim() !== ''));
	const waitingText = $derived(splitPaste(paste).filter((l) => l.on).length);
	const count = $derived(on.length + noted.length + waitingText);
	const answers = $derived(
		checkable.filter((id) => checks[id]).length + approvable.filter((i) => approved[i.id]).length
	);
	const label = $derived(recordLabel(chosen, count, answers));
	const commentLabel = (id: string) => {
		const c = forChanges?.comments.get(id);
		return c ? `${c.number ? `${c.number}. ` : ''}${c.body || 'No text'}` : 'Comment';
	};

	function addLines(text: string) {
		const items = new Set(forChanges?.items.map((i) => i.id));
		lines = [...lines, ...splitPaste(text).map((l) => ({ ...l, id: nextLine++, item: items.has(about) ? about : '' }))];
	}
	/**
	 * Leaving the box turns its text into lines, which moves everything below it: never under a finger
	 * that is down, or the click that left the box would land beside its button (S3).
	 */
	let pressing = false;
	let left = false;
	function leave() {
		left = true;
		if (!pressing) setTimeout(takeLeft, 150);
	}
	function takeLeft() {
		if (!left || pressing) return;
		left = false;
		// Back in the box: still writing.
		if (document.activeElement?.id !== `${uid}-paste`) take();
	}
	function released() {
		pressing = false;
		if (left) setTimeout(takeLeft, 150);
	}
	/** "Changes" was chosen: the next thing is writing, unless the person went on already. */
	function writeNext(box: HTMLTextAreaElement) {
		const at = document.activeElement;
		if (lines.length === 0 && noted.length === 0 && (!at || at === document.body || at.closest('.said .choices'))) box.focus();
	}
	/** What is in the box becomes lines: on paste, on Enter, after leaving it and before recording. */
	function take() {
		if (paste.trim() === '') return;
		addLines(paste);
		paste = '';
	}
	function onpaste(event: ClipboardEvent) {
		const text = event.clipboardData?.getData('text') ?? '';
		if (!text.includes('\n')) return;
		event.preventDefault();
		take();
		addLines(text);
	}
	function onkeydown(event: KeyboardEvent) {
		if (event.key !== 'Enter' || event.isComposing) return;
		event.preventDefault();
		take();
	}
	/** "The whole version", then the version's items. */
	function itemOptions(items: { id: string; name: string }[]): Option[] {
		return [{ value: '', label: 'The whole version' }, ...items.map((i) => ({ value: i.id, label: i.name }))];
	}
	function setAbout(item: string) {
		about = item;
		lines = lines.map((l) => ({ ...l, item }));
	}

	// ---- recording
	/** The lines already written as logged comments by a recording that was refused. */
	let posted = $state<{ id: string; text: string; item: string }[]>([]);
	const worksheet = (versionId: string) => `${base}/versions/${versionId}/logged-comments`;

	async function dropPosted(): Promise<boolean> {
		for (const p of [...posted]) {
			try {
				const res = await sendJson(fetch, 'DELETE', `${worksheet(postedOn)}/${p.id}`);
				if (!res.ok && res.status !== 404) return false;
			} catch {
				return false;
			}
			posted = posted.filter((x) => x.id !== p.id);
		}
		return true;
	}
	let postedOn = '';

	/** Write the ticked lines as logged comments; a refusal is the answer to show. */
	async function post(versionId: string): Promise<Response | null> {
		const want = on.map((l) => ({ text: l.text.trim(), item: l.item }));
		const same =
			postedOn === versionId &&
			posted.length === want.length &&
			want.every((w, i) => w.text === posted[i].text && w.item === posted[i].item);
		if (same) return null;
		if (posted.length > 0 && !(await dropPosted())) throw new Error('kept');
		if (want.length === 0) return null;
		const res = await sendJson(
			fetch,
			'POST',
			`${worksheet(versionId)}/bulk`,
			{ items: want.map((w) => ({ body: w.text, ...(w.item ? { item_id: w.item } : {}) })) },
			{ headers: { 'Idempotency-Key': newIdempotencyKey() } }
		);
		if (!res.ok) return res;
		const { ids } = (await res.json()) as { ids: string[] };
		postedOn = versionId;
		posted = want.map((w, i) => ({ id: ids[i], ...w }));
		return null;
	}

	const MESSAGES: Record<string, string> = {
		plan_changed: 'The plan changed while you were writing. Check the dates and record again.',
		already_confirmed: 'The plan is confirmed already.',
		already_decided: 'This date was answered meanwhile.',
		request_stale: 'The agreed date changed since this was asked. Send a new request.',
		dates_out_of_order:
			'The plan changed since this was asked: the new date would now be out of order with the other dates. Record a no, or withdraw the request.',
		plan_sent: 'The plan waits for them too. Tick "Yes to the plan" as well, or record this after it.',
		batch_changed: 'The comments changed meanwhile. Check the list, then record again.',
		nothing_to_record: 'Write or paste at least one comment.',
		too_many_items: 'One recording takes up to 50 comments. Record the rest after it.',
		bad_characters: 'One of the comments has a character that cannot be saved. Line breaks and tabs are fine.'
	};

	/** Why it cannot be recorded as it stands; null when it can. */
	function problem(): string | null {
		if (chosen.length === 0) return 'Choose what they said.';
		const plan = chosen.find((c) => c.kind === 'plan');
		if (plan?.kind === 'plan' && plan.problem) return plan.problem;
		if (overview?.project.plan_status === 'sent' && !plan && chosen.some((c) => c.kind === 'date' && c.approve)) return MESSAGES.plan_sent;
		if (changes) {
			if (!forChanges) return 'The version is still loading. Try again in a moment.';
			if (on.length + noted.length + answers === 0) return MESSAGES.nothing_to_record;
			if (on.length > 50) return MESSAGES.too_many_items;
			if (on.some((l) => [...l.text.trim()].length > MAX_BODY)) return 'Keep a comment under 4,000 characters.';
		}
		return null;
	}

	async function record(event: SubmitEvent) {
		event.preventDefault();
		if (mutator.busy || !overview) return;
		message = '';
		take();
		await tick();
		const wrong = problem();
		if (wrong) {
			if (chosen.length === 0) choiceError = wrong;
			else message = wrong;
			return;
		}
		// UX 10.3: only "No" to the plan: nothing to record, the plan opens for changes.
		if (toRecord.length === 0 && planNo) {
			open = false;
			await goto(`/projects/${encodeURIComponent(projectId)}#edit-plan`);
			return;
		}
		const agreed = await agreement?.agreed();
		if (!agreed) return;
		const plan = chosen.find((c): c is Extract<Choice, { kind: 'plan' }> => c.kind === 'plan');
		const dates = chosen.filter((c): c is Extract<Choice, { kind: 'date' }> => c.kind === 'date');
		const feedback = changes && forChanges ? { version: changes.versionId, checkable: [...checkable], noted: [...noted] } : null;
		const thenPlan = planNo;
		const result = await mutator.run<S['RecordedAnswer']>(
			async () => {
				if (feedback) {
					const refused = await post(feedback.version);
					if (refused) return refused;
				}
				return sendJson(
					fetch,
					'POST',
					`${base}/record`,
					{
						agreed,
						...(plan ? { plan: { ...(plan.version ? { version: plan.version } : {}), dates: plan.dates } } : {}),
						...(dates.length > 0 ? { date_changes: dates.map((d) => ({ id: d.id, approve: d.approve })) } : {}),
						...(feedback
							? {
									feedback_version: {
										version_id: feedback.version,
										logged: [...feedback.noted, ...posted.map((p) => p.id)],
										checkable: feedback.checkable,
										verdicts: feedback.checkable.filter((id) => checks[id]).map((id) => ({ comment_id: id, verified: true })),
										approve_items: approvable.filter((i) => approved[i.id]).map((i) => i.id)
									}
								}
							: {}),
						...(approval ? { approve_version: approval.versionId } : {})
					},
					{ headers: { 'Idempotency-Key': newIdempotencyKey() } }
				);
			},
			{ messages: MESSAGES, invalidate, done: (a) => (a ? recordedText(a) : 'Recorded.') }
		);
		if (result.status === 'ok') {
			posted = [];
			open = false;
			if (result.data) onrecorded?.(result.data);
			if (thenPlan) await goto(`/projects/${encodeURIComponent(projectId)}#edit-plan`);
			return;
		}
		message = messageOf(result, { confirmed: true });
		if (result.status === 'error' && result.res) {
			// Something moved: show what is true now, with everything typed still here.
			await load();
			if (changes) await loadVersion(changes.versionId);
		}
	}

	const dirty = $derived(paste.trim() !== '' || lines.length > 0 || agreedTouched);
	async function cancel() {
		if (mutator.busy || confirmState.current) return;
		if (dirty) {
			const ok = await confirmAction({
				title: 'Close without recording?',
				body: 'What you wrote here is not saved.',
				confirmLabel: 'Close without recording',
				cancelLabel: 'Keep writing',
				danger: true
			});
			if (!ok) return;
		}
		open = false;
		if (posted.length > 0) void dropPosted();
	}
	function escape(event: KeyboardEvent) {
		if (event.key !== 'Escape' || !open || confirmState.current) return;
		// An open list or calendar inside the dialog takes this Escape for itself.
		if (document.querySelector('.ui-panel[data-state="open"]')) return;
		event.preventDefault();
		event.stopPropagation();
		void cancel();
	}
</script>

<!-- Before the dialog's own layer sees it: closing asks first when something was written. -->
<svelte:window onkeydowncapture={escape} onpointerdowncapture={() => (pressing = true)} onpointerupcapture={released} onpointercancelcapture={released} />

{#snippet question(q: { group: string; question: string; options: Choice[] })}
	<li>
		<fieldset class="question" aria-describedby={choiceError ? `${uid}-choice-error` : undefined}>
			<legend class="sr-only">{q.question}</legend>
			<ul>{#each q.options as c (c.key)}{@render answer(c)}{/each}</ul>
		</fieldset>
	</li>
{/snippet}

{#snippet answer(c: Choice)}
	{@const isOn = ticked.includes(c.key)}
	<li>
		<label class="choice">
			<!-- UX 10.3: one answer per question, so radio buttons; pressing the chosen one again clears it. -->
			<input
				type="radio"
				name="{uid}-{c.group}"
				value={c.key}
				checked={isOn}
				onclick={(e) => {
					if (isOn) e.currentTarget.checked = false;
					ticked = toggleChoice(ticked, c, choices);
					choiceError = '';
				}}
			/>
			<span>{c.label}</span>
		</label>
		{#if isOn}
			<div class="under">
				{#if c.effect.length > 1}
					<p>{c.effect[0]}</p>
					<ul class="facts">{#each c.effect.slice(1) as line (line)}<li>{line}</li>{/each}</ul>
				{:else if c.effect.length === 1}
					<p>{c.effect[0]}</p>
				{/if}
				{#if c.kind === 'plan' && c.problem}<p class="warn">{c.problem}</p>{/if}
				{#if c.kind === 'approve'}
					{#each unsent as u, ui (`${ui}:${u.name}`)}
						<p class="warn" data-testid="not-sent">{u.count} unsent {u.count === 1 ? 'comment' : 'comments'} by {u.name} will not be sent.</p>
					{/each}
					{#if forApproval?.panel.logged.length}
						<p class="warn">{forApproval.panel.logged.length === 1 ? '1 comment you noted' : `${forApproval.panel.logged.length} comments you noted`} for them will not be recorded.</p>
					{/if}
					{#if c.notMade > 0}
						<p class="warn">{c.notMade === 1 ? '1 comment is' : `${c.notMade} comments are`} not made yet. Approving accepts the version as it is.</p>
					{/if}
				{/if}
				{#if c.kind === 'changes'}{@render comments()}{/if}
			</div>
		{/if}
	</li>
{/snippet}

{#snippet comments()}
	{#if !forChanges}
		<p>Loading the version.</p>
	{:else}
		<label class="lbl" for="{uid}-paste">{lines.length > 0 ? 'Add more' : 'Paste or type what they said. Each line is a comment.'}</label>
		<textarea id="{uid}-paste" class="input" rows={lines.length > 0 ? 1 : 3} bind:value={paste} {onpaste} {onkeydown} onblur={leave} use:writeNext data-testid="said-paste"></textarea>
		{#if forChanges.items.length > 1 && lines.length > 0}
			<label class="about">
				<span class="lbl">About</span>
				<Select value={about} label="About" options={itemOptions(forChanges.items)} onValueChange={setAbout} />
			</label>
		{/if}
		{#if lines.length > 0 || noted.length > 0}
			<ul class="lines" aria-label="Comments to record">
				{#each noted as id (id)}
					<li class="line"><span class="kept">{commentLabel(id)}</span><span class="small">Noted in the review</span></li>
				{/each}
				{#each lines as line, i (line.id)}
					<li class="line" class:off={!line.on} data-testid="said-line">
						<label class="tick"><input type="checkbox" bind:checked={line.on} /><span class="sr-only">Record comment {i + 1}</span></label>
						<div class="words">
							<textarea class="input" rows="1" aria-label="Comment {i + 1}" bind:value={line.text} disabled={!line.on}></textarea>
							{#if !line.on}<span class="small">Not a comment</span>{/if}
							{#if line.on && forChanges.items.length > 1}
								<Select label="Comment {i + 1} is about" options={itemOptions(forChanges.items)} bind:value={line.item} />
							{/if}
						</div>
					</li>
				{/each}
			</ul>
		{/if}
		{#if count > 0}<p class="small" data-testid="said-round">{recordNotice(forChanges.panel.round_next)}</p>{/if}
		{#if checkable.length > 0 || approvable.length > 0}
			<details>
				<summary>They also checked or approved something</summary>
				{#if checkable.length > 0}
					<fieldset>
						<legend class="lbl">Fixes they checked</legend>
						{#each checkable as id (id)}
							<label class="choice"><input type="checkbox" bind:checked={checks[id]} /><span>{checkedLine(commentLabel(id)).replace(' · ', ': ')}</span></label>
						{/each}
					</fieldset>
				{/if}
				{#if approvable.length > 0}
					<fieldset>
						<legend class="lbl">Items they approved</legend>
						{#each approvable as i (i.id)}
							<label class="choice"><input type="checkbox" bind:checked={approved[i.id]} /><span>{i.name}</span></label>
						{/each}
					</fieldset>
				{/if}
				{#if count === 0 && answers > 0}<p class="small">This uses no round: it records only what they checked or approved.</p>{/if}
			</details>
		{/if}
	{/if}
{/snippet}

<Dialog {open} title="Record the client's answer" class="said" dismissible={false}>
	{#if overview}<p class="project">{overview.project.name}, {client}</p>{/if}
	{#if failed}
		<FormMessage message={NETWORK_ERROR} />
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={cancel}>Close</button>
			<button type="button" class="btn" onclick={() => void load()}>Try again</button>
		</div>
	{:else if !overview}
		<p role="status">Loading what is open.</p>
		<div class="ui-dialog__actions"><button type="button" class="btn quiet" onclick={cancel}>Close</button></div>
	{:else if choices.length === 0}
		<p>Nothing waits for an answer from {client} now.</p>
		<div class="ui-dialog__actions"><button type="button" class="btn quiet" onclick={cancel}>Close</button></div>
	{:else}
		<form onsubmit={record} oninput={() => (message = '')} onchange={() => ((message = ''), (choiceError = ''))} novalidate>
			<fieldset>
				<legend class="lbl">What did they say?</legend>
				<ul class="choices">{#each questionsOf(main) as q (q.group)}{@render question(q)}{/each}</ul>
				{#if choiceError}<p class="choice-error" id="{uid}-choice-error" data-testid="said-choice-error">{choiceError}</p>{/if}
				{#if rest.length > 0}
					{#if showAll || rest.some((c) => ticked.includes(c.key))}
						<ul class="choices">{#each questionsOf(rest) as q (q.group)}{@render question(q)}{/each}</ul>
					{:else}
						<button type="button" class="btn quiet small" onclick={() => (showAll = true)}>Something else too?</button>
					{/if}
				{/if}
			</fieldset>
			<AgreedFields
				bind:this={agreement}
				bind:touched={agreedTouched}
				reader={client}
				hideReader
				min={overview.project.created_on ? addYears(overview.project.created_on, -1) : undefined}
			/>
			<FormMessage {message} />
			<!-- Round 3, 13: only "Kestrel Films sees this. It can't be undone." stays in sight with the
			     buttons, at both widths; how to correct it reads with the form. The wrapper draws no box
			     (the foot sticks to the form) and names the whole warning for the tests. -->
			<div class="permanent" data-testid="record-permanent">
				<Permanent reader={client} nobody={nobodySignsIn} part="rest" />
				<div class="foot">
					<Permanent reader={client} nobody={nobodySignsIn} part="short" />
					<div class="ui-dialog__actions">
						<button type="button" class="btn quiet" aria-disabled={mutator.busy ? 'true' : undefined} onclick={cancel}>Cancel</button>
						<button type="submit" class="btn" aria-disabled={mutator.busy ? 'true' : undefined} data-testid="said-record" data-guide="said-record">
							{mutator.busy ? 'Recording' : label}
						</button>
					</div>
				</div>
			</div>
		</form>
	{/if}
</Dialog>

<style>
	.project {
		margin: calc(-1 * var(--space-2)) 0 var(--space-4);
		color: var(--text-2);
	}
	form {
		display: grid;
		gap: var(--space-5);
	}
	fieldset {
		border: 0;
		margin: 0;
		padding: 0;
		min-width: 0;
	}
	.lbl {
		display: block;
		padding: 0;
		margin-bottom: var(--space-1);
		font: var(--t-label);
		color: var(--text-2);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	/* Padding above and below: two wrapped answers ran together (UI audit 23 Dec, 69). */
	.choice {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		min-height: var(--hit);
		padding-block: var(--space-2);
		color: var(--text-strong);
		cursor: pointer;
	}
	.question {
		border-bottom: 1px solid var(--border);
	}
	.choice-error {
		margin: var(--space-1) 0 0;
		font: var(--t-label);
		color: var(--danger);
	}
	.choice input,
	.tick input {
		flex: none;
	}
	.under {
		display: grid;
		gap: var(--space-2);
		padding: 0 0 var(--space-3) 30px;
	}
	.under p {
		margin: 0;
	}
	.facts {
		color: var(--text-strong);
	}
	.warn {
		color: var(--warning);
	}
	.about {
		display: grid;
		max-width: 360px;
	}
	.lines {
		border-top: 1px solid var(--border);
	}
	.line {
		display: flex;
		align-items: flex-start;
		gap: var(--space-2);
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
	}
	.kept {
		flex: 1;
		min-width: 0;
		color: var(--text-strong);
	}
	.tick {
		display: grid;
		place-items: center;
		width: 28px;
		min-height: var(--hit);
		flex: none;
		cursor: pointer;
	}
	.words {
		flex: 1;
		min-width: 0;
		display: grid;
		gap: var(--space-1);
	}
	.words textarea {
		field-sizing: content;
		resize: none;
	}
	.off textarea {
		color: var(--text-2);
		text-decoration: line-through;
	}
	.small {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	summary {
		min-height: var(--hit);
		display: flex;
		align-items: center;
		cursor: pointer;
		color: var(--text-strong);
		text-decoration: underline;
		text-decoration-thickness: 1px;
		text-decoration-color: var(--control-line);
		text-underline-offset: 4px;
	}
	/* No box of its own: the rest of the warning is a row of the form and the foot sticks to it. */
	.permanent {
		display: contents;
	}
	/* The buttons and the short warning stay in sight however many comments there are. */
	.foot {
		position: sticky;
		bottom: calc(-1 * var(--space-5));
		display: grid;
		gap: var(--space-3);
		margin: 0 calc(-1 * var(--space-5)) calc(-1 * var(--space-5));
		padding: var(--space-3) var(--space-5) var(--space-5);
		border-top: 1px solid var(--border);
		background: var(--surface-1);
	}
	form .ui-dialog__actions {
		margin-top: 0;
	}
	/* One divider over the foot: the foot's own line, not the kit's "more below" line as well
	   (UI audit 23 Dec, round 2, 34); and no fade from the row, which greyed the warning above it
	   (round 3, 13). */
	.foot .ui-dialog__actions {
		box-shadow: none;
	}
	.foot .ui-dialog__actions::before {
		content: none;
	}
	/* A phone's sheet has narrower sides and the safe area at its foot. */
	@media (max-width: 767px) {
		.foot {
			bottom: calc(-1 * (var(--space-4) + env(safe-area-inset-bottom)));
			gap: var(--space-2);
			margin: 0 calc(-1 * var(--space-4)) calc(-1 * (var(--space-4) + env(safe-area-inset-bottom)));
			padding: var(--space-3) var(--space-4) calc(var(--space-4) + env(safe-area-inset-bottom));
		}
		.foot .ui-dialog__actions {
			padding-top: 0;
		}
		/* A field reached by Tab stops above the foot (the warning and two full-width buttons). */
		:global(.ui-dialog.said) {
			scroll-padding-bottom: 12rem;
		}
	}
</style>
