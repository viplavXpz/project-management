<!--
	Plan 8 H3 (D4-D6): export a project's decision history, for studio people with
	`history.export`. "Download CSV" saves the file at once and names its fingerprint (the SHA-256
	the audit log keeps). "Make PDF" asks the server to print it, waits ("Preparing PDF…", through the
	end of the job, and says so after 2 minutes) and then offers "Download PDF" (a 5-minute link). Leaving the page stops the wait.
-->
<script lang="ts">
	import { api, postJson } from '$lib/api/client';
	import { errorText } from '$lib/admin/errors';
	import { EXPORT_ORDER_NOTE, FINGERPRINT_NOTE } from './notes';
	import { pollExport, SLOW_TEXT, type ExportStatusView } from './poll';

	let { projectId }: { projectId: string } = $props();

	type PdfState =
		| { kind: 'idle' }
		| { kind: 'preparing' }
		| { kind: 'ready'; url: string; fingerprint: string }
		| { kind: 'failed'; message: string };

	let csvBusy = $state(false);
	let csvMessage = $state<string | null>(null);
	let csvFingerprint = $state<string | null>(null);
	let pdf = $state<PdfState>({ kind: 'idle' });
	let slow = $state(false);

	const PDF_FAILED = "Couldn't make the PDF. Try again, or use CSV.";
	let leave: AbortController | null = null;

	$effect(() => () => leave?.abort());

	/** The file name from `Content-Disposition` (the ASCII one the API sets). */
	function fileNameOf(res: Response, fallback: string): string {
		const cd = res.headers.get('content-disposition') ?? '';
		const m = /filename="([^"]+)"/.exec(cd);
		return m?.[1] ?? fallback;
	}

	async function downloadCsv() {
		if (csvBusy) return;
		csvBusy = true;
		csvMessage = null;
		csvFingerprint = null;
		try {
			const res = await api(fetch, `/api/projects/${encodeURIComponent(projectId)}/history/export.csv`);
			if (!res.ok) {
				csvMessage = await errorText(res);
				return;
			}
			const blob = await res.blob();
			const href = URL.createObjectURL(blob);
			const a = document.createElement('a');
			a.href = href;
			a.download = fileNameOf(res, 'decision-history.csv');
			document.body.appendChild(a);
			a.click();
			a.remove();
			setTimeout(() => URL.revokeObjectURL(href), 10_000);
			csvFingerprint = res.headers.get('x-export-fingerprint');
		} catch {
			csvMessage = 'Something went wrong on our side and nothing was changed. Please try again in a moment.';
		} finally {
			csvBusy = false;
		}
	}

	async function makePdf() {
		if (pdf.kind === 'preparing') return;
		leave?.abort();
		leave = new AbortController();
		const signal = leave.signal;
		pdf = { kind: 'preparing' };
		slow = false;
		let exportId: string;
		try {
			const res = await postJson(fetch, `/api/projects/${encodeURIComponent(projectId)}/history/export`, {
				format: 'pdf'
			});
			if (res.status !== 202) {
				pdf = { kind: 'failed', message: await errorText(res) };
				return;
			}
			exportId = ((await res.json()) as { export_id: string }).export_id;
		} catch {
			pdf = { kind: 'failed', message: PDF_FAILED };
			return;
		}
		const got = await pollExport(
			async (s) => {
				const res = await api(fetch, `/api/exports/${encodeURIComponent(exportId)}`, { signal: s });
				return res.ok ? ((await res.json()) as ExportStatusView) : null;
			},
			{ signal, onSlow: () => (slow = true) }
		);
		if (got.kind === 'aborted') return;
		pdf =
			got.kind === 'ready' && got.status.url
				? { kind: 'ready', url: got.status.url, fingerprint: got.status.fingerprint }
				: { kind: 'failed', message: PDF_FAILED };
	}
</script>

<div class="export" data-testid="history-export">
	<p class="muted note" data-testid="export-order-note">{EXPORT_ORDER_NOTE}</p>
	<div class="buttons">
		<button class="btn quiet" type="button" aria-disabled={csvBusy} onclick={downloadCsv}>
			Download CSV
		</button>
		{#if pdf.kind === 'ready'}
			<a class="btn quiet" href={pdf.url} rel="noopener noreferrer" data-testid="download-pdf">Download PDF</a>
			<button class="btn text" type="button" onclick={makePdf}>Make a new PDF</button>
		{:else}
			<button class="btn quiet" type="button" aria-disabled={pdf.kind === 'preparing'} onclick={makePdf}>
				{pdf.kind === 'preparing' ? 'Preparing PDF…' : 'Make PDF'}
			</button>
		{/if}
	</div>
	<div aria-live="polite">
		{#if csvMessage}
			<p class="error">{csvMessage}</p>
		{/if}
		{#if csvFingerprint}
			<p class="muted fingerprint" data-testid="csv-fingerprint">
				CSV downloaded. Fingerprint (SHA-256): <code>{csvFingerprint}</code>. {FINGERPRINT_NOTE}
			</p>
		{/if}
		{#if pdf.kind === 'preparing' && slow}
			<p class="muted" data-testid="pdf-slow">{SLOW_TEXT}</p>
		{/if}
		{#if pdf.kind === 'ready'}
			<p class="muted fingerprint">
				The PDF is ready; the link works for 5 minutes. Fingerprint (SHA-256): <code>{pdf.fingerprint}</code>.
				{FINGERPRINT_NOTE}
			</p>
		{:else if pdf.kind === 'failed'}
			<p class="error">{pdf.message}</p>
		{/if}
	</div>
</div>

<style>
	.export {
		display: grid;
		gap: var(--space-2);
	}
	.buttons {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		align-items: center;
	}
	.fingerprint {
		overflow-wrap: anywhere;
		margin: 0;
	}
	.note {
		margin: 0;
	}
	.error {
		margin: 0;
		color: var(--danger, inherit);
	}
	code {
		font-size: 0.85em;
	}
</style>
