<script lang="ts">
	/**
	 * "Find numbers and emails" (Apollo): asks the server what a press would take and cost, shows
	 * it ("12 leads have no email, 30 have no number. Up to 12 email credits and 240 phone
	 * credits…"), then Find both, Emails only or Cancel. The search runs in the background.
	 * Used on an Apollo import's page, in the People table's bulk bar, and (17 Dec) in the lead
	 * page's "…" menu for one lead (`button={false}`: the menu calls `ask()`).
	 */
	import { postJson } from '$lib/api/client';
	import ActionButton from '$lib/ui/ActionButton.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import { NETWORK_ERROR } from '$lib/ui/mutate.svelte';
	import { PHONES_OFF, fetchRefusal, moreLine, skippedLine, type FetchPreview, type FetchTarget, type FetchView } from './apollo-fetch';
	import { n } from './counts';
	import ApolloNotSetUp from './ApolloNotSetUp.svelte';

	let {
		target,
		notSetUp = false,
		look = 'quiet',
		button = true,
		title = 'Find numbers and emails',
		onstarted
	}: {
		target: FetchTarget;
		/** Known up front (from the setup checklist): the button is greyed and says why. */
		notSetUp?: boolean;
		look?: 'main' | 'quiet' | 'text';
		/** False: no button of its own; a menu item calls `ask()`. */
		button?: boolean;
		/** The dialog's title ("Find number and email" for one lead). */
		title?: string;
		onstarted?: (v: FetchView) => void;
	} = $props();

	let open = $state(false);
	let busy = $state(false);
	let preview = $state<FetchPreview | null>(null);
	let message = $state('');

	async function codeOf(res: Response): Promise<string> {
		try {
			return ((await res.json()) as { error?: string }).error ?? '';
		} catch {
			return '';
		}
	}

	/** What a press would cost, in the dialog (or the refusal, said in a toast for leads). */
	export async function ask() {
		if (busy) return;
		busy = true;
		message = '';
		try {
			const res = await postJson(fetch, '/api/sales/apollo/fetch/preview', target);
			if (!res.ok) {
				const sentence = fetchRefusal(await codeOf(res));
				if ('person_ids' in target || !button) toast(sentence, 'error');
				else message = sentence;
				return;
			}
			preview = (await res.json()) as FetchPreview;
			open = true;
		} catch {
			message = NETWORK_ERROR;
		} finally {
			busy = false;
		}
	}

	async function press(phones: boolean) {
		if (busy) return;
		busy = true;
		message = '';
		try {
			const res = await postJson(fetch, '/api/sales/apollo/fetch', { ...target, phones });
			if (!res.ok) {
				message = fetchRefusal(await codeOf(res));
				return;
			}
			const v = (await res.json()) as FetchView;
			open = false;
			toast(`Finding ${phones ? 'numbers and emails' : 'emails'} for ${n(v.total)} ${v.total === 1 ? 'lead' : 'leads'}.`);
			onstarted?.(v);
		} catch {
			message = NETWORK_ERROR;
		} finally {
			busy = false;
		}
	}

	const nothing = $derived(!!preview && (preview.too_many || preview.taken === 0));
</script>

{#if button}
<span class="apollo-fetch">
	{#if notSetUp}
		<button type="button" class="btn {look === 'main' ? '' : look}" aria-disabled="true" aria-describedby="apollo-off-why" data-testid="apollo-fetch">Find numbers and emails</button>
		<span id="apollo-off-why"><ApolloNotSetUp /></span>
	{:else}
		<ActionButton
			{look}
			action={{
				label: 'Find numbers and emails',
				onclick: () => void ask(),
				busy: busy && !open,
				testid: 'apollo-fetch'
			}}
		/>
	{/if}
	{#if message && !open}<span class="msg" role="alert" data-testid="apollo-fetch-message">{message}</span>{/if}
</span>
{/if}

<Dialog bind:open {title} size="sm" dismissible={!busy} class="apollo-fetch-dialog">
	{#if preview}
		{#if preview.too_many}
			<p data-testid="apollo-fetch-cost">{fetchRefusal('too_many')}</p>
		{:else if preview.taken === 0}
			<p data-testid="apollo-fetch-cost">{fetchRefusal('nothing_to_find')}</p>
		{:else}
			<p data-testid="apollo-fetch-cost">{preview.sentence}</p>
		{/if}
		{#if skippedLine(preview.skipped)}<p class="note">{skippedLine(preview.skipped)}</p>{/if}
		{#if moreLine(preview.more, preview.cap)}<p class="note">{moreLine(preview.more, preview.cap)}</p>{/if}
		{#if !nothing && !preview.phones_reachable}<p class="note" data-testid="apollo-fetch-phones-off">{PHONES_OFF}</p>{/if}
		{#if message}<p class="msg" role="alert">{message}</p>{/if}
		<div class="ui-dialog__actions">
			<button type="button" class="btn quiet" onclick={() => (open = false)} data-testid="apollo-fetch-cancel">Cancel</button>
			{#if !nothing}
				<ActionButton
					look="quiet"
					action={{
						label: 'Emails only',
						onclick: () => void press(false),
						busy,
						reason: preview.need_email === 0 ? 'These leads all have an email.' : undefined,
						testid: 'apollo-fetch-emails'
					}}
				/>
				<ActionButton
					look="main"
					action={{
						label: 'Find both',
						onclick: () => void press(true),
						busy,
						reason: preview.phones_reachable ? undefined : PHONES_OFF,
						testid: 'apollo-fetch-both'
					}}
				/>
			{/if}
		</div>
	{/if}
</Dialog>

<style>
	.apollo-fetch {
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		flex-wrap: wrap;
	}
	.msg {
		margin: 0;
		color: var(--text);
	}
	.note {
		color: var(--text-2);
	}
</style>
