<!--
	Rows of things to do, on the studio home and in a project's "Now": one sentence, one quiet line,
	and the buttons that do it here (assign, answer, ask for a date, record, copy a message). The
	first row of `main` has the page's one orange button. Every row keeps its own error beside it.
-->
<script lang="ts">
	import { page } from '$app/state';
	import { sendJson } from '$lib/api/client';
	import type { components } from '$lib/api/schema';
	import ClientSaid from '$lib/said/ClientSaid.svelte';
	import type { Subject } from '$lib/said/said';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Status from '$lib/ui/Status.svelte';
	import { confirmAction } from '$lib/ui/confirm.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import DayBar from '$lib/ui/DayBar.svelte';
	import AssignDialog from './AssignDialog.svelte';
	import ExtraRoundDialog from './ExtraRoundDialog.svelte';
	import NewDateDialog, { type NewDate } from './NewDateDialog.svelte';
	import NoteDialog from './NoteDialog.svelte';
	import { messageFor } from './message';
	import { sendPlan } from './send-plan';
	import { actionLabel, lateText, subjectOf, thingFacts, thingSentence, type HomeAction, type Thing } from './things';

	let { label, rows, today, main = false, showProject = true, limit, waiting = [], planHere, readOnly = false, testid }: {
		/** Names the list. */
		label: string;
		rows: Thing[];
		today: string;
		/** The first row's button is the page's main one. */
		main?: boolean;
		/** The project as a link in each row (the home). */
		showProject?: boolean;
		/** At most this many at first; the rest behind one button. */
		limit?: number;
		/** What waits on the clients: the copied message of an invited person is about that. */
		waiting?: Thing[];
		/** On the project page "Send the plan" is below the plan itself: take the person there. */
		planHere?: () => void;
		/** A preview: rows without buttons. */
		readOnly?: boolean;
		testid?: string;
	} = $props();

	const mutator = useMutator();
	let all = $state(false);
	const shown = $derived(limit && !all ? rows.slice(0, limit) : rows);

	let assigning = $state<Thing | null>(null);
	let extra = $state<Thing | null>(null);
	let newDate = $state<NewDate | null>(null);
	let reason = $state<{ id: string; name: string } | null>(null);
	let said = $state(false);
	let saidAbout = $state<{ projectId: string; subject: Subject | null }>({ projectId: '', subject: null });
	let problems = $state<Record<string, string>>({});

	const has = (project: string | null | undefined, cap: string) => {
		const me = page.data.me as components['schemas']['MeResponse'];
		return me.studio_caps.includes(cap) || !!(me.project_caps as Record<string, string[]>)[project ?? '']?.includes(cap);
	};

	/** Where a row's sentence leads: the thing itself. */
	function hrefOf(t: Thing): string {
		if (t.kind === 'double_booking') return scheduleHref(t);
		const base = `/projects/${t.project_id}`;
		if (t.actions.includes('release_final')) return `${base}/files#finals`;
		if (['unassigned_feedback', 'extra_round', 'version_ready_to_share', 'review'].includes(t.kind) && t.version_id) return `${base}/versions/${t.version_id}`;
		if (['plan_not_sent', 'plan_question', 'confirm_plan'].includes(t.kind)) return `${base}#plan`;
		if (t.kind === 'decide_date_change') return `${base}#change-${t.request_id}`;
		return t.milestone_id ? `${base}?open=${t.milestone_id}` : base;
	}
	function scheduleHref(t: Thing): string {
		const clash = t.person_id && t.from ? `&clash=${t.person_id}~${t.from}` : '';
		return `/schedule?view=person&from=${t.from && t.from > today ? t.from : today}${clash}`;
	}
	/** Actions that are links: the work itself is on that page. */
	function linkOf(a: HomeAction, t: Thing): string | undefined {
		if (a === 'share_version' || a === 'release_final') return hrefOf(t);
		if (a === 'fix_double_booking') return scheduleHref(t);
		if (a === 'send_plan' && t.dates_to_set && showProject) return `/projects/${t.project_id}#plan`;
		return undefined;
	}

	async function run(t: Thing, call: () => Promise<Response>, done: string, options: { undo?: () => Promise<Response>; confirmed?: boolean } = {}) {
		problems[t.key] = '';
		const result = await mutator.run(call, { done, undo: options.undo });
		problems[t.key] = messageOf(result, { confirmed: options.confirmed });
	}

	const capital = (s: string) => s.charAt(0).toUpperCase() + s.slice(1);

	async function copy(t: Thing) {
		try {
			await navigator.clipboard.writeText(messageFor(t, location.origin, today, waiting));
			toast('Message copied. Paste it in WhatsApp');
		} catch {
			problems[t.key] = 'This browser does not allow copying. Open the thing and copy its address.';
		}
	}

	async function act(a: HomeAction, t: Thing) {
		const base = `/api/projects/${t.project_id}`;
		switch (a) {
			case 'record_answer':
				saidAbout = { projectId: t.project_id!, subject: subjectOf(t) };
				said = true;
				return;
			case 'assign_comments':
				assigning = t;
				return;
			case 'decide_extra_round':
				extra = t;
				return;
			case 'write_reason':
				reason = { id: t.project_id!, name: t.project_name! };
				return;
			case 'copy_message':
				return copy(t);
			case 'ask_new_date': {
				const d = t.new_date;
				if (!d) return;
				newDate = {
					projectId: t.project_id!,
					milestoneId: d.milestone_id,
					name: d.milestone_name,
					agreed: d.agreed_date,
					to: d.suggested_date,
					reason: t.kind === 'client_late' ? `The feedback on ${t.milestone_name} came ${t.overdue_days === 1 ? '1 day' : `${t.overdue_days} days`} later than planned` : '',
					nobodyCanAnswer: t.client_can_answer === false
				};
				return;
			}
			case 'settle_delay':
				return run(t, () => sendJson(fetch, 'POST', `${base}/delay-flags/${t.flag_id}/settle`), 'The dates stay as they are');
			case 'answer_plan_question':
				return run(t, () => sendJson(fetch, 'POST', `${base}/plan/questions/${t.question_id}/answered`), 'Marked as answered');
			case 'resend_invitation': {
				const people = t.invited ?? [];
				return run(
					t,
					async () => {
						let last = new Response(null, { status: 204 });
						for (const p of people) {
							last = await sendJson(fetch, 'POST', `/api/admin/invitations/${p.invitation_id}/resend`);
							if (!last.ok) return last;
						}
						return last;
					},
					`Invitation sent again to ${people.map((p) => p.name).join(' and ')}`
				);
			}
			case 'send_plan': {
				if (planHere) return planHere();
				const out = await sendPlan({
					projectId: t.project_id!,
					mutator,
					canInvite: has(t.project_id, 'client.invite'),
					canRecord: has(t.project_id, 'client_decision.record')
				});
				problems[t.key] = out.message;
				return;
			}
			case 'archive_project': {
				const ok = await confirmAction({
					title: `Archive ${t.project_name}?`,
					body: 'It leaves the list (you can still open it and bring it back later). Nothing is deleted.',
					confirmLabel: 'Archive project'
				});
				if (!ok) return;
				return run(t, () => sendJson(fetch, 'POST', `${base}/archive`), `${t.project_name} archived`, {
					undo: () => sendJson(fetch, 'POST', `${base}/unarchive`),
					confirmed: true
				});
			}
		}
	}
</script>

<!-- The role is written out: Safari drops it from a list without bullets. -->
<!-- svelte-ignore a11y_no_redundant_roles -->
<ul role="list" aria-label={label} data-testid={testid}>
	{#each shown as t, i (t.key)}
		{@const facts = thingFacts(t, today)}
		{@const late = lateText(t)}
		{@const sentence = thingSentence(t, today)}
		<li data-testid="thing" data-kind={t.kind}>
			<div class="text">
				<a class="what" href={hrefOf(t)}>{sentence}</a>
				<p class="facts">
					{#if showProject && t.project_id}<a class="project" href="/projects/{t.project_id}">{t.project_name}</a>{facts.length > 0 ? ', ' : late ? ' ' : ''}{/if}<span
						>{showProject ? facts.join(', ') : capital(facts.join(', '))}</span
					>
					{#if late}<Status kind="late" text={late} />{/if}
				</p>
				{#if t.urgency}<div class="bar"><DayBar urgency={t.urgency} {today} size="mini" cost={false} /></div>{/if}
			</div>
			{#if !readOnly && t.actions.length > 0}
				<div class="acts">
					{#each [...t.actions].reverse() as a (a)}
						{@const first = a === t.actions[0]}
						{@const look = !first ? 'text' : main && i === 0 ? '' : 'quiet'}
						{@const name = `${actionLabel(a, t)}${t.project_name ? `, ${t.project_name}` : ''}`}
						{@const href = linkOf(a, t)}
						{#if href}
							<a class="btn {look}" {href} aria-label={name}>{actionLabel(a, t)}</a>
						{:else}
							<button type="button" class="btn {look}" aria-label={name} aria-disabled={mutator.busy ? 'true' : undefined} onclick={() => void act(a, t)}
								>{actionLabel(a, t)}</button
							>
						{/if}
					{/each}
				</div>
			{/if}
			{#if problems[t.key]}<div class="problem"><FormMessage message={problems[t.key]} /></div>{/if}
		</li>
	{/each}
</ul>
{#if shown.length < rows.length}
	<button type="button" class="btn text more" onclick={() => (all = true)}>Show {rows.length - shown.length} more</button>
{/if}

<AssignDialog thing={assigning} onclose={() => (assigning = null)} />
<ExtraRoundDialog thing={extra} onclose={() => (extra = null)} />
<NewDateDialog request={newDate} onclose={() => (newDate = null)} />
<NoteDialog project={reason} late onclose={() => (reason = null)} />
<ClientSaid bind:open={said} projectId={saidAbout.projectId} subject={saidAbout.subject} />

<style>
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	li {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		align-items: center;
		gap: 0 var(--space-4);
		min-height: var(--row);
		padding: var(--space-2) 0;
		border-bottom: 1px solid var(--border);
	}
	.text {
		min-width: 0;
		hyphens: auto;
		overflow-wrap: anywhere;
	}
	.what {
		font: var(--t-strong);
		color: var(--text-strong);
		text-decoration: none;
	}
	.what:hover {
		text-decoration: underline;
	}
	.facts {
		margin: 0;
		color: var(--text-2);
	}
	.bar {
		margin: var(--space-1) 0 0;
	}
	.project {
		color: var(--text);
	}
	.acts {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.problem {
		grid-column: 1 / -1;
	}
	.more {
		margin-top: var(--space-2);
		padding: 0;
	}
	@media (max-width: 767px) {
		li {
			grid-template-columns: minmax(0, 1fr);
			gap: var(--space-2);
			padding: var(--space-3) 0;
		}
		.what,
		.project {
			display: inline-block;
			padding: 2px 0;
		}
		.acts {
			flex-direction: row-reverse;
			flex-wrap: wrap;
			justify-content: flex-end;
		}
		.acts > .btn:not(.text) {
			flex: 1 1 auto;
		}
	}
</style>
