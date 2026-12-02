<!--
	Notification settings (Plan 7 D5, D6, D9): which categories reach the person by email and
	WhatsApp (switches; Email for Reviews, and so on), the WhatsApp master switch, the time zone,
	what happens at night, and a test message. Every switch saves at once. Admin alerts are listed
	without switches: they cannot be turned off. At phone width the table becomes one card per
	category.
-->
<script lang="ts">
	import { sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import { CATEGORIES, CHANNEL_LABEL, switchLabel } from './labels';
	import {
		emailStatus,
		outsideSentence,
		switchState,
		testDone,
		testIntro,
		visibleCategories,
		whatsappStatus
	} from './prefs';
	import { detectTimeZone, zoneNames } from './timezone';
	import type { CategoryRow, ChannelKey, NotifySettings } from './types';

	let { settings, readOnly = false }: { settings: NotifySettings; readOnly?: boolean } = $props();

	const m = useMutator();
	let message = $state('');
	let attempt = $state(0);

	const detected = detectTimeZone();
	const zones = $derived(zoneNames(settings.time_zone.tz, detected));
	const channels: ChannelKey[] = ['email', 'whatsapp'];

	// One at a time, in order: a second switch clicked while the first is still saving waits its
	// turn instead of being dropped.
	let queue: Promise<void> = Promise.resolve();
	function run(call: () => Promise<Response>, done: string, revert?: () => void): Promise<void> {
		queue = queue.then(() => runNow(call, done, revert));
		return queue;
	}

	async function runNow(call: () => Promise<Response>, done: string, revert?: () => void) {
		message = '';
		const result = await m.run(call, { done });
		message = messageOf(result);
		if (result.status !== 'ok') revert?.();
		if (message) attempt++;
	}

	function setPref(row: CategoryRow, channel: ChannelKey, el: HTMLInputElement) {
		const on = el.checked;
		void run(
			() => sendJson(fetch, 'PUT', '/api/me/notify/prefs', { category: row.key, channel, on }),
			'Saved',
			() => (el.checked = !on)
		);
	}

	function setWhatsapp(el: HTMLInputElement) {
		const on = el.checked;
		void run(
			() => sendJson(fetch, 'PUT', '/api/me/notify/whatsapp', { on }),
			on ? 'WhatsApp is on' : 'WhatsApp is off',
			() => (el.checked = !on)
		);
	}

	function setZone(el: HTMLSelectElement) {
		const tz = el.value;
		const before = settings.time_zone.tz;
		void run(
			() => sendJson(fetch, 'PUT', '/api/me/time-zone', { tz, source: 'manual' }),
			'Time zone saved',
			() => (el.value = before)
		);
	}

	function sendTest() {
		void run(() => sendJson(fetch, 'POST', '/api/me/notify/test'), testDone(settings));
	}
</script>

<div class="settings">
	<section class="card" aria-labelledby="how">
		<h2 id="how">How we reach you</h2>
		<p>{emailStatus(settings)}</p>
		<div class="master">
			<label class="switch-row">
				<input
					type="checkbox"
					role="switch"
					class="switch"
					checked={settings.whatsapp.on && settings.whatsapp.available}
					disabled={!settings.whatsapp.available || readOnly}
					onchange={(e) => setWhatsapp(e.currentTarget)}
					aria-describedby="wa-status"
				/>
				<span>WhatsApp</span>
			</label>
			<p id="wa-status" class="muted">{whatsappStatus(settings)}</p>
		</div>
		{#if outsideSentence(settings)}
			<p class="muted" role="status" data-testid="sending-off">{outsideSentence(settings)}</p>
		{:else if !settings.reachable}
			<p class="error-text" role="status">
				Right now nothing can reach you outside the portal. You will still see everything in your notifications
				here.
			</p>
		{/if}
		<FormMessage {message} {attempt} />
	</section>

	<section class="card" aria-labelledby="what">
		<h2 id="what">What you hear about</h2>
		<p class="muted">
			Everything is on until you turn it off. Notifications in the portal itself are always kept.
		</p>
		<table class="prefs">
			<caption class="sr-only">Which notifications reach you by email and by WhatsApp</caption>
			<thead>
				<tr>
					<th scope="col">Notification</th>
					{#each channels as ch (ch)}
						<th scope="col">{CHANNEL_LABEL[ch]}</th>
					{/each}
				</tr>
			</thead>
			<tbody>
				{#each visibleCategories(settings.categories) as row (row.key)}
					<tr data-category={row.key}>
						<th scope="row">
							<span class="name">{CATEGORIES[row.key].label}</span>
							<span class="muted desc">{CATEGORIES[row.key].description}</span>
						</th>
						{#if row.always_on}
							<td class="always" colspan="2">Always sent</td>
						{:else}
							{#each channels as ch (ch)}
								{@const sw = switchState(row, ch, settings)}
								<td data-channel={ch}>
									<span class="cell-label" aria-hidden="true">{CHANNEL_LABEL[ch]}</span>
									{#if sw}
										<input
											type="checkbox"
											role="switch"
											class="switch"
											checked={sw.on}
											disabled={sw.disabled || readOnly}
											aria-label={switchLabel(ch, row.key)}
											aria-describedby={sw.reason ? `why-${row.key}-${ch}` : undefined}
											onchange={(e) => setPref(row, ch, e.currentTarget)}
										/>
										{#if sw.reason}
											<span class="reason muted" id={`why-${row.key}-${ch}`}>{sw.reason}</span>
										{/if}
									{:else}
										<span class="none muted">Not used</span>
									{/if}
								</td>
							{/each}
						{/if}
					</tr>
				{/each}
			</tbody>
		</table>
	</section>

	<section class="card" aria-labelledby="when">
		<h2 id="when">When we send</h2>
		<label for="tz">Your time zone</label>
		<select
			id="tz"
			class="field"
			value={settings.time_zone.tz}
			disabled={readOnly}
			onchange={(e) => setZone(e.currentTarget)}
			aria-describedby="tz-help"
		>
			{#each zones as z (z)}
				<option value={z}>{z.replaceAll('_', ' ')}{z === detected ? ' (detected)' : ''}</option>
			{/each}
		</select>
		<p id="tz-help" class="muted">
			{#if settings.time_zone.source === 'default'}
				We have not seen your time zone yet, so we use India time (IST).
			{:else if settings.time_zone.source === 'manual'}
				You chose this time zone.
			{:else}
				Taken from your browser. Choose another one to keep it.
			{/if}
		</p>
		<p data-testid="quiet-hours">
			Quiet hours: 9 pm – 9 am (your time). Emails and WhatsApp messages created then wait until 9 am. Sign-in codes
			and system alerts are never held.
		</p>
	</section>

	<section class="card" aria-labelledby="test">
		<h2 id="test">Try it</h2>
		<p class="muted" data-testid="test-intro">{testIntro(settings)}</p>
		<button type="button" class="btn secondary" aria-disabled={m.busy || readOnly} onclick={() => !readOnly && sendTest()}>
			Send me a test message
		</button>
	</section>
</div>

<style>
	.settings {
		display: flex;
		flex-direction: column;
		gap: var(--space-5);
	}
	h2 {
		font-size: 1.1rem;
	}
	.master {
		margin-top: var(--space-3);
	}
	.switch-row {
		display: inline-flex;
		align-items: center;
		gap: var(--space-3);
		min-height: 44px;
		font-weight: 600;
		color: var(--text-strong);
	}
	.prefs {
		width: 100%;
		border-collapse: collapse;
	}
	.prefs th,
	.prefs td {
		text-align: left;
		vertical-align: top;
		padding: var(--space-3) var(--space-2);
		border-bottom: 1px solid var(--border);
	}
	.prefs thead th {
		color: var(--text-2);
		font-weight: 600;
		font-size: 0.85rem;
	}
	.prefs tbody th {
		font-weight: 400;
		color: var(--text);
	}
	.prefs tbody th .name {
		display: block;
		color: var(--text-strong);
		font-weight: 600;
	}
	.desc {
		display: block;
		font-size: 0.9rem;
	}
	.cell-label {
		display: none;
	}
	.reason,
	.none {
		display: block;
		font-size: 0.85rem;
		margin-top: var(--space-1);
		max-width: 16rem;
	}
	.always {
		color: var(--text-2);
	}
	/* A switch: a checkbox drawn as a track with a knob; the position and a word, not colour
	   alone, say whether it is on (screen readers read "on" / "off" from the role). */
	.switch {
		appearance: none;
		-webkit-appearance: none;
		position: relative;
		flex: none;
		width: 48px;
		height: 28px;
		margin: 8px 0;
		border-radius: 14px;
		background: var(--surface-3);
		border: 2px solid var(--text-2);
		cursor: pointer;
		transition: background-color 120ms ease-out;
	}
	.switch::after {
		content: '';
		position: absolute;
		top: 2px;
		left: 2px;
		width: 20px;
		height: 20px;
		border-radius: 50%;
		background: var(--text-2);
		transition: transform 120ms ease-out;
	}
	.switch:checked {
		background: var(--accent);
		border-color: var(--accent);
	}
	.switch:checked::after {
		transform: translateX(20px);
		background: var(--on-accent);
	}
	.switch:disabled {
		opacity: 0.55;
		cursor: not-allowed;
	}
	.switch:focus-visible {
		outline: 2px solid var(--text-strong);
		outline-offset: 3px;
	}
	label[for='tz'] {
		display: block;
		font-weight: 600;
		margin-bottom: var(--space-2);
		color: var(--text-strong);
	}
	#tz {
		max-width: 24rem;
	}
	/* Phone width: one card per category, switches beside their channel names. */
	@media (max-width: 640px) {
		.prefs,
		.prefs tbody,
		.prefs tr,
		.prefs th,
		.prefs td {
			display: block;
		}
		.prefs thead {
			position: absolute;
			width: 1px;
			height: 1px;
			overflow: hidden;
			clip-path: inset(50%);
		}
		.prefs tr {
			padding: var(--space-3) 0;
			border-bottom: 1px solid var(--border);
		}
		.prefs th,
		.prefs td {
			border-bottom: none;
			padding: var(--space-1) 0;
		}
		.prefs td[data-channel] {
			display: grid;
			grid-template-columns: 1fr auto;
			align-items: center;
			column-gap: var(--space-3);
		}
		.cell-label {
			display: block;
			grid-column: 1;
			color: var(--text);
		}
		.prefs td[data-channel] .switch {
			grid-column: 2;
		}
		.prefs td[data-channel] .reason,
		.prefs td[data-channel] .none {
			grid-column: 1 / -1;
			max-width: none;
		}
		.prefs td[data-channel] .none {
			grid-column: 2;
			margin: 0;
		}
	}
</style>
