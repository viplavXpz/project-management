<script lang="ts">
	/**
	 * The call brief (16 Dec 2026, design D): what a rep reads in ten seconds before dialling,
	 * nothing folded away. Three labelled blocks:
	 *  - Before you call (UI round 2, no. 8: "On this call" read wrong with no call on): the next action (press it to change it), the last call, the tries, the last
	 *    note, what was sent, the meeting;
	 *  - the person: role, their time, LinkedIn, email, where they came from, the contact rules;
	 *  - the company: client or prospect, industry, site and city, founded, LinkedIn, switchboard,
	 *    what the studio made for them, and who else is there with their status and rep.
	 * Company facts come from Apollo's free answer (owner: no credits) or what someone typed.
	 */
	import { currentZone, istToday } from '$lib/format';
	import Icon from '$lib/ui/Icon.svelte';
	import { CHECK, CHEVRON_DOWN, CHEVRON_RIGHT, CLOSE } from '$lib/ui/icons';
	import { onMount } from 'svelte';
	import MeetingLine from '../google/MeetingLine.svelte';
	import { repZone } from '../rep-zone';
	import { colleagueStatus } from './colleague-status';
	import {
		cameFrom,
		clientLine,
		contactRules,
		firstName,
		groupNumber,
		industryText,
		lastCallLine,
		linkedinText,
		localTimeLine,
		sentLine,
		siteText,
		webHref,
		withUsLine
	} from './brief';
	import type { PersonDetail } from './types';

	let {
		person,
		nextText,
		due = null,
		tries,
		note,
		noteMeta,
		canSetNext,
		onsetnext,
		onbook,
		onedit,
		booked = 0,
		formOpen = false,
		layout = 'wide'
	}: {
		person: PersonDetail;
		/** The next action in words ("Call back today at 15:00", "None set"). */
		nextText: string;
		/** `due` today, `late` before today, else null. */
		due?: 'due' | 'late' | null;
		/** "2 of 6", "0 of 6". */
		tries: string;
		/** The last note, one paragraph; empty for none. */
		note: string;
		/** "Mon 14 Dec · Ravi Rep". */
		noteMeta: string;
		canSetNext: boolean;
		onsetnext: () => void;
		onbook: () => void;
		/** Open Edit details (`contact`: at the contact switches). */
		onedit: (at?: 'contact' | 'company') => void;
		/** A meeting was just booked: the meeting line reads again. */
		booked?: number;
		/** The outcome card is open: the next action changes when it is saved. */
		formOpen?: boolean;
		/** `phone`: one column. */
		layout?: 'wide' | 'phone';
	} = $props();

	// Under 1366 px (and not a phone) the person and the company are one line each, opened with a
	// press (29 Dec). A different lead starts folded again.
	let small = $state(false);
	onMount(() => {
		const q = window.matchMedia('(min-width: 768px) and (max-width: 1365.98px)');
		const set = () => (small = q.matches);
		set();
		q.addEventListener('change', set);
		return () => q.removeEventListener('change', set);
	});
	const folds = $derived(small && layout === 'wide');
	const personId = $derived(person.id);
	let openPerson = $state(false);
	let openCompany = $state(false);
	$effect(() => {
		void personId;
		openPerson = false;
		openCompany = false;
	});
	const personShown = $derived(!folds || openPerson);
	const companyShown = $derived(!folds || openCompany);

	const zone = $derived(currentZone());
	// The tries count the unanswered calls since the lead was last reached: an answered call, or a
	// status set by hand, starts them again. A miss that moves a lead nobody has reached on keeps
	// the count (B1, owner 24 Dec). So 0 can follow a "try 1 of 5" in Activity.
	const triesReset = $derived(person.tries === 0 && !!person.last_call);
	const last = $derived(lastCallLine(person.last_call, zone));
	const sent = $derived(sentLine(person.sent, zone));
	const theirTime = $derived(localTimeLine(person.time_zone, repZone.zone));
	const came = $derived(cameFrom(person, zone, istToday()));
	const rules = $derived(contactRules(person));
	const co = $derived(person.company ?? null);
	const site = $derived(co ? webHref(co.website) : null);
	const coLinked = $derived(co ? webHref(co.linkedin_url) : null);
	const linkedin = $derived(webHref(person.linkedin_url));
	const withUs = $derived(co ? withUsLine(co) : '');
	const industry = $derived(co ? industryText(co) : '');
	const place = $derived(co?.location?.trim() ?? '');
	const hasMeeting = $derived(!!person.meeting_at || !!person.meeting_id);
	/** A way that is not possible, in words: "No email yet" while the lead has no address, else
	 *  "No WhatsApp" and the like (the reason is the tooltip and the button's name). */
	const ruleOff = (r: { label: string; why: string }) => (r.label === 'Email' && r.why === 'no address' ? 'No email yet' : `No ${r.label}`);
	// The headline only when it says more than the role (it often starts with it).
	const headline = $derived(
		person.headline && !person.headline.toLowerCase().includes((person.job_title ?? '').trim().toLowerCase() || '\u0000') ? person.headline.trim() : ''
	);
	// The people there: the caller's own (with status and rep), then the other reps' (rep only).
	// Someone who sees every lead (a manager, the closer) gets the same people in both: an other
	// reps' entry whose name and rep are already in the first list is left out (round 6, 8.2: the
	// company's people were listed twice, the second time with no status and no link).
	const PEOPLE_SHOWN = 4;
	const sameName = (s: string | null | undefined) => (s ?? '').trim().toLowerCase();
	const listed = $derived(new Set(person.colleagues.map((c) => `${sameName(c.name)}\u0000${sameName(c.owner_name)}`)));
	const people = $derived([
		...person.colleagues.map((c) => ({
			key: c.id,
			href: `/sales/people/${c.id}`,
			name: c.name,
			title: c.job_title ?? '',
			state: [colleagueStatus(c, new Map()), firstName(c.owner_name)].filter(Boolean).join(' · ')
		})),
		...(co?.also_here ?? []).filter((a) => !listed.has(`${sameName(a.name)}\u0000${sameName(a.rep_name)}`)).map((a, i) => ({
			key: `also-${i}`,
			href: null,
			name: a.name,
			title: a.job_title ?? '',
			state: a.rep_name ? firstName(a.rep_name) : 'Nobody yet'
		}))
	]);
</script>

<div class="brief" class:phone={layout === 'phone'} data-testid="lead-summary">
	<section class="blk wide" aria-labelledby="brief-call-h">
		<h2 id="brief-call-h">Before you call</h2>
		<div class="trio">
			<div class="fact">
				<div class="k">Next action</div>
				<div class="v" data-testid="next-step">
					{#if canSetNext}
						<button type="button" class="link-v" onclick={onsetnext} title="Change the next action" data-testid="set-next-action-open">{nextText}</button>
					{:else}
						{nextText}
					{/if}
					<!-- "due" beside a step that says "today" already says it twice (UI round 2, no. 3). -->
					{#if due === 'late' || (due === 'due' && !/\btoday\b/i.test(nextText))}<span class="due" class:late={due === 'late'}><span class="dot" aria-hidden="true"></span>{due}</span>{/if}
				</div>
				{#if formOpen}<div class="s">Changes when you save</div>{/if}
			</div>
			<div class="fact">
				<div class="k">Last call</div>
				<div class="v n" data-testid="last-call">
					{#if last}{last.result}{' '}<span class="s">{`· ${last.when}`}</span>{:else}<span class="s">None yet</span>{/if}
				</div>
			</div>
			<div class="fact">
				<div class="k">Tries</div>
				<div class="v n num" data-testid="tries">{tries}</div>
				{#if triesReset}<div class="s">since the lead was last reached</div>{/if}
			</div>
		</div>
		{#if note}
			<p class="quote">
				<span data-testid="last-note">{note}</span>
				<span class="s">Last note{noteMeta ? ` · ${noteMeta}` : ''}</span>
			</p>
		{/if}
		<dl class="tags">
			{#if sent}
				<dt>Sent</dt>
				<dd data-testid="brief-sent">{sent}</dd>
			{/if}
			<dt>Meeting</dt>
			<dd class="meeting">
				{#if hasMeeting}
					<MeetingLine personId={person.id} fromStatus={person.meeting_at ? { at: person.meeting_at, remarks: person.meeting_remarks } : null} version={booked} />
				{:else}
					None booked · <button type="button" class="link" onclick={onbook} data-testid="brief-book">Book meeting</button>
				{/if}
			</dd>
		</dl>
	</section>

	<section class="blk" class:wide={folds} class:shut={!personShown} aria-labelledby="brief-person-h" data-testid="brief-person">
		<h2>
			{#if folds}
				<button type="button" class="fold" aria-expanded={openPerson} onclick={() => (openPerson = !openPerson)} data-testid="brief-person-fold">
					<Icon path={openPerson ? CHEVRON_DOWN : CHEVRON_RIGHT} size={16} />
					<span id="brief-person-h">{firstName(person.name) || 'The person'}</span>
					{#if !openPerson}
						<span class="sum">
							{#each rules as r (r.label)}<span class="ok" class:no={!r.ok}><Icon path={r.ok ? CHECK : CLOSE} size={14} />{r.ok ? r.label : ruleOff(r)}</span>{/each}
							{#if theirTime}<span>{theirTime}</span>{/if}
						</span>
					{/if}
				</button>
			{:else}
				<span id="brief-person-h">{firstName(person.name) || 'The person'}</span>
			{/if}
			{#if personShown}<span class="sp"></span><button type="button" class="link" onclick={() => onedit()} data-testid="person-edit">Edit</button>{/if}
		</h2>
		{#if personShown}
		<dl class="kv">
			<!-- No empty rows (29 Dec): Edit has every field. -->
			{#if person.job_title || headline}
				<dt>Role</dt>
				<dd class="wrap">{person.job_title ?? ''}{#if headline}<span class="s">{person.job_title ? ` · ${headline}` : headline}</span>{/if}</dd>
			{/if}
			{#if theirTime}
				<dt>Local time</dt>
				<dd data-testid="their-time">{theirTime}</dd>
			{/if}
			{#if linkedin}
				<dt>LinkedIn</dt>
				<dd><a href={linkedin} target="_blank" rel="noopener noreferrer">{linkedinText(person.linkedin_url)}</a></dd>
			{/if}
			{#if person.email}
				<dt>Email</dt>
				<dd><a href="mailto:{person.email}">{person.email}</a></dd>
			{/if}
			{#if came}
				<dt>Came from</dt>
				<dd class="wrap" data-testid="came-from">{came}</dd>
			{/if}
			<dt>Contact</dt>
			<dd class="wrap">
				<button type="button" class="rules" onclick={() => onedit('contact')} aria-label="{rules.map((r) => (r.ok ? r.label : ruleOff(r))).join(', ')}. Change the contact rules" data-testid="contact-rules">
					<!-- What is not possible says so in words, never struck through (UI round 2, no. 8: a
					     struck "Email" read as deleted). -->
					{#each rules as r (r.label)}
						<span class="ok" class:no={!r.ok} title={r.ok ? undefined : r.why}><Icon path={r.ok ? CHECK : CLOSE} size={14} />{r.ok ? r.label : ruleOff(r)}</span>
					{/each}
				</button>
			</dd>
		</dl>
		{/if}
	</section>

	<section class="blk" class:wide={folds && !!co} class:shut={!!co && !companyShown} aria-labelledby="brief-company-h" data-testid="brief-company">
		<h2>
			{#if folds && co}
				<button type="button" class="fold" aria-expanded={openCompany} onclick={() => (openCompany = !openCompany)} data-testid="brief-company-fold">
					<Icon path={openCompany ? CHEVRON_DOWN : CHEVRON_RIGHT} size={16} />
					<span id="brief-company-h">{openCompany ? 'Company' : co.name}</span>
					{#if !openCompany}
						<span class="sum">
							<span class="client" class:prospect={!co.client_since}>{clientLine(co, zone)}</span>
							{#if people.length}<span>{people.length} {people.length === 1 ? 'other' : 'others'} here: {people.map((p) => p.name).join(', ')}</span>{/if}
						</span>
					{/if}
				</button>
			{:else}
				<span id="brief-company-h">Company</span>
			{/if}
			{#if co && companyShown}<span class="sp"></span><a href="/companies/{co.id}" data-testid="person-company-open">Open</a>{/if}
		</h2>
		{#if co && companyShown}
			<div class="cohd">
				<b>{co.name}</b>
				<span class="client" class:prospect={!co.client_since}>{clientLine(co, zone)}</span>
			</div>
			<dl class="kv">
				{#if industry}
					<dt>Industry</dt>
					<dd>{industry}</dd>
				{/if}
				{#if site || place}
					<dt>Website</dt>
					<dd class="wrap">{#if site}<a href={site} target="_blank" rel="noopener noreferrer">{siteText(co.website)}</a>{/if}{#if site && place}{' · '}{/if}{place}</dd>
				{/if}
				{#if co.founded_year}
					<dt>Founded</dt>
					<dd class="num">{co.founded_year}</dd>
				{/if}
				{#if coLinked}
					<dt>LinkedIn</dt>
					<dd><a href={coLinked} target="_blank" rel="noopener noreferrer">{linkedinText(co.linkedin_url)}</a></dd>
				{/if}
				{#if co.phone}
					<dt>Phone</dt>
					<dd class="num">{groupNumber(co.phone)}</dd>
				{/if}
				{#if withUs}
					<dt>With us</dt>
					<dd class="wrap" data-testid="with-us">{withUs}</dd>
				{/if}
			</dl>
			{#if people.length}
				<ul class="ppl" aria-label="Others at {co.name}">
					{#each people.slice(0, PEOPLE_SHOWN) as p (p.key)}
						<li class="r" data-testid="colleague-row">
							<span class="who">
								{#if p.href}<a href={p.href}><b>{p.name}</b></a>{:else}<b>{p.name}</b>{/if}
								{#if p.title}<span class="t">{p.title}</span>{/if}
							</span>
							<span class="st">{p.state}</span>
						</li>
					{/each}
					{#if people.length > PEOPLE_SHOWN}
						<li class="r rest"><a href="/companies/{co.id}">{people.length - PEOPLE_SHOWN} more at {co.name}</a></li>
					{/if}
				</ul>
			{/if}
		{:else if !co && person.company_name}
			<div class="cohd"><b>{person.company_name}</b></div>
		{:else if !co}
			<p class="s none">No company yet. <button type="button" class="link" onclick={() => onedit('company')} data-testid="brief-add-company">Add one</button></p>
		{/if}
	</section>
</div>

<style>
	.brief {
		container: brief / inline-size;
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
		gap: var(--space-3);
		align-content: start;
		min-width: 0;
	}
	.brief.phone {
		grid-template-columns: minmax(0, 1fr);
		gap: 10px;
	}
	.blk {
		min-width: 0;
		padding: var(--space-3) 14px;
		border-radius: var(--radius-card);
		background: var(--surface-1);
	}
	.blk.wide {
		grid-column: 1 / -1;
	}
	/* A narrow brief stacks the person and the company. */
	@container brief (max-width: 560px) {
		.blk {
			grid-column: 1 / -1;
		}
	}
	.blk.shut {
		padding-block: var(--space-1);
	}
	.blk.shut h2 {
		margin: 0;
	}
	.fold {
		display: flex;
		flex: 0 1 auto;
		align-items: center;
		gap: var(--space-2);
		min-width: 0;
		min-height: var(--hit-s);
		padding: 0;
		border: 0;
		background: none;
		color: inherit;
		font: inherit;
		letter-spacing: inherit;
		text-transform: inherit;
		text-align: start;
		cursor: pointer;
	}
	.fold > :global(svg) {
		flex: none;
	}
	.fold > span:not(.sum) {
		flex: 0 1 auto;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		color: var(--text-strong);
	}
	/* With a summary beside it, a long company name takes at most half the line. */
	.fold > span:has(+ .sum) {
		flex: none;
		max-width: 50%;
	}
	.sum {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		min-width: 0;
		overflow: hidden;
		white-space: nowrap;
		font: var(--t-label);
		font-weight: 400;
		letter-spacing: 0;
		text-transform: none;
	}
	.sum > span {
		flex: none;
	}
	.sum > span:last-child {
		flex: 0 1 auto;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	h2 {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		margin: 0 0 var(--space-2);
		font: var(--t-tiny);
		color: var(--text-2);
		letter-spacing: 0.04em;
		text-transform: uppercase;
	}
	h2 .sp {
		flex: 1;
	}
	h2 a,
	h2 .link {
		text-transform: none;
		letter-spacing: 0;
		font: var(--t-label);
		color: var(--text-strong);
	}
	.link,
	.link-v,
	.rules {
		padding: 0;
		border: 0;
		background: none;
		color: var(--text-strong);
		font: inherit;
		text-align: start;
		cursor: pointer;
	}
	.link {
		font-weight: 600;
	}
	/* Links read as links: a thin underline (UI round 2, no. 8: "Book meeting", "Edit" and "Open"
	   had none). */
	.link,
	h2 a {
		text-decoration: underline;
		text-decoration-thickness: 1px;
		text-decoration-color: var(--control-line);
		text-underline-offset: 3px;
	}
	.link:hover,
	h2 a:hover {
		text-decoration-color: currentColor;
	}
	/* A phone: each link is a 44 px press round its words (they were 18 to 20 px tall; round 5,
	   8.10: Edit, Book meeting and the next action's "First call" too). The box itself is 44 px
	   tall, by padding that negative margins take back, so the words keep their line; an
	   invisible layer makes a short word 44 px wide. */
	.phone .link,
	.phone .link-v,
	.phone h2 a {
		position: relative;
		display: inline-block;
		box-sizing: border-box;
		min-height: 44px;
		padding-block: 12px;
		margin-block: -12px;
	}
	.phone .link::after,
	.phone .link-v::after,
	.phone h2 a::after {
		content: '';
		position: absolute;
		left: 50%;
		top: 0;
		width: max(100%, 44px);
		height: 100%;
		transform: translateX(-50%);
	}
	.link-v {
		font: var(--t-strong);
		text-decoration: underline;
		text-decoration-color: var(--control-line);
		text-decoration-thickness: 1px;
		text-underline-offset: 4px;
	}
	.link-v:hover {
		text-decoration-color: currentColor;
	}
	.trio {
		display: grid;
		grid-template-columns: 1.15fr 1fr 0.8fr;
		gap: var(--space-3);
	}
	.phone .trio {
		grid-template-columns: 1fr 1fr;
	}
	.fact {
		min-width: 0;
	}
	.k {
		font: var(--t-tiny);
		color: var(--text-2);
	}
	.v {
		margin-top: 1px;
		font: var(--t-strong);
		color: var(--text-strong);
		overflow-wrap: anywhere;
	}
	.v.n {
		font: var(--t-body);
	}
	.s {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.due {
		display: inline-flex;
		align-items: center;
		gap: 5px;
		margin-left: var(--space-1);
		font: var(--t-label);
		color: var(--text-strong);
	}
	.dot {
		width: 8px;
		height: 8px;
		border-radius: 50%;
		background: var(--tone-orange);
	}
	.due.late {
		color: var(--danger);
	}
	.due.late .dot {
		background: var(--danger);
	}
	.quote {
		display: grid;
		margin: 10px 0 0;
		padding: var(--space-2) 10px;
		border-left: 2px solid var(--control-line);
		border-radius: 0 var(--radius-s) var(--radius-s) 0;
		background: var(--surface-2);
		color: var(--text);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	.quote .s {
		margin-top: 2px;
		font: var(--t-tiny);
		white-space: normal;
	}
	.tags {
		display: grid;
		grid-template-columns: 92px minmax(0, 1fr);
		gap: 6px 10px;
		align-items: baseline;
		margin: 10px 0 0;
	}
	.phone .tags {
		grid-template-columns: 78px minmax(0, 1fr);
	}
	.tags dt {
		font: var(--t-label);
		color: var(--text-2);
	}
	.tags dd {
		margin: 0;
		min-width: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-strong);
		overflow-wrap: anywhere;
	}
	/* The meeting's own buttons are small here: the brief is for reading. */
	.meeting :global(.meetings) {
		gap: var(--space-1);
	}
	.meeting :global(.meeting .btn) {
		min-height: var(--hit-s);
		padding: 0 var(--space-2);
		font: var(--t-label);
		font-weight: 600;
	}
	.meeting :global(.note) {
		font: var(--t-tiny);
	}
	.kv {
		display: grid;
		grid-template-columns: 76px minmax(0, 1fr);
		gap: 5px 10px;
		align-items: baseline;
		margin: 0;
	}
	.phone .kv {
		grid-template-columns: 84px minmax(0, 1fr);
	}
	.kv dt {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.kv dd {
		margin: 0;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-strong);
	}
	.kv dd.wrap {
		white-space: normal;
		overflow-wrap: anywhere;
	}
	.rules {
		display: inline-flex;
		flex-wrap: wrap;
		gap: 2px var(--space-2);
		font: var(--t-label);
		font-weight: 400;
	}
	.ok {
		display: inline-flex;
		align-items: center;
		gap: 4px;
		color: var(--text-strong);
	}
	.ok :global(svg) {
		color: var(--success);
	}
	.ok.no {
		color: var(--text-2);
	}
	.ok.no :global(svg) {
		color: var(--danger);
	}
	.cohd {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 4px var(--space-2);
		margin-bottom: var(--space-2);
	}
	.cohd b {
		font: var(--t-strong);
		color: var(--text-strong);
	}
	.client {
		display: inline-flex;
		align-items: center;
		height: 20px;
		padding: 0 7px;
		border-radius: var(--radius-round);
		font: var(--t-tiny);
		color: var(--client);
		background: color-mix(in srgb, var(--client) 14%, transparent);
		white-space: nowrap;
	}
	.client.prospect {
		color: var(--text);
		background: var(--surface-3);
	}
	.ppl {
		display: grid;
		gap: 4px;
		margin: var(--space-2) 0 0;
		padding: 6px 0 0;
		border-top: 1px solid var(--border);
		list-style: none;
	}
	.r {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		gap: var(--space-2);
		align-items: baseline;
		font: var(--t-label);
	}
	.r .who {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
	}
	.r a {
		/* A link of its own in a row: at least 24 px tall (WCAG 2.5.8), so the rows' names are not
		   targets that crowd each other. */
		display: inline-flex;
		align-items: center;
		min-height: 24px;
		text-decoration: none;
	}
	.r a:hover b {
		text-decoration: underline;
	}
	.r b {
		color: var(--text-strong);
		font-weight: 600;
	}
	.r .t {
		margin-left: 4px;
		color: var(--text-2);
		font-weight: 400;
	}
	.r .st {
		color: var(--text);
		font-weight: 400;
		white-space: nowrap;
	}
	.r.rest {
		grid-template-columns: 1fr;
	}
	.none {
		margin: 0;
	}
</style>
