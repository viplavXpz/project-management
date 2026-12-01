/**
 * Pure helpers for the Brief and references, Final delivery and Admin → Jobs screens (Plan 3,
 * Task 19). No `$app/*` imports: unit-tested in Node.
 */
import { failureSentence } from '$lib/admin/errors';
import { istToday } from '$lib/format';
import { dayText } from './history';

const KIND: Record<string, string> = {
	video: 'Video',
	image: 'Image',
	model: '3D model',
	document: 'Document'
};

/** A media kind in words ("3D model"). */
export function kindLabel(kind: string): string {
	return KIND[kind] ?? 'File';
}

/** The status of a final master or brief file as shown to the studio. Failures use the same
 *  sentences as the versions pages (`FILE_FAILURE_TEXT`, P-12). */
export function finalStatusText(status: string, failureCode: string | null | undefined): string {
	switch (status) {
		case 'ready':
			return 'Checked (SHA-256)';
		case 'uploading':
			return 'Uploading';
		case 'uploaded':
		case 'processing':
			return 'Checking';
		case 'corrupt':
			return `Corrupt: ${failureSentence('corrupt')}`;
		case 'rejected':
			return 'Upload stopped: this upload never finished. Upload the file again.';
		case 'failed':
			return `Failed: ${failureSentence(failureCode)}`;
		default:
			return status;
	}
}

/** Why a final version cannot be released yet, or null when it can. Mirrors the API's
 *  `empty_version` and `files_not_ready` refusals. */
export function releaseBlocker(items: { status: string }[]): string | null {
	if (items.length === 0) return 'Add at least one master file before releasing.';
	if (items.some((i) => i.status !== 'ready'))
		return 'Some masters are still being checked or failed the check. Release is possible once every master shows "Checked (SHA-256)".';
	return null;
}

/** The longest reason for taking a release back (the API's `withdraw_reason_too_long`). */
export const MAX_WITHDRAW_REASON = 300;

/** Why a withdrawal reason would be refused (the API's code), or null when it is fine. Counts
 *  characters after trimming, as the server does. */
export function withdrawReasonProblem(reason: string): 'withdraw_reason_required' | 'withdraw_reason_too_long' | null {
	const length = [...reason.trim()].length;
	if (length === 0) return 'withdraw_reason_required';
	if (length > MAX_WITHDRAW_REASON) return 'withdraw_reason_too_long';
	return null;
}

/** The studio's calendar day (IST) of a withdrawal, as "4 Dec". */
export function takenBackDay(instant: string): string {
	const at = new Date(instant);
	return Number.isNaN(at.getTime()) ? instant : dayText(istToday(at));
}

const JOB_KIND: Record<string, string> = {
	process_video: 'Process video',
	process_image: 'Process image',
	process_model: 'Process 3D model',
	process_final: 'Check final master',
	process_brief: 'Process brief file',
	render_model_poster: 'Render 3D poster',
	expire_uploads: 'Expire old uploads',
	gc_objects: 'Clean up storage',
	// Plan 8 H3
	decision_export_pdf: 'Make decision-history PDF'
};

/** A job kind in words, or the kind itself for one this screen does not know yet. */
export function jobKindLabel(kind: string): string {
	return JOB_KIND[kind] ?? kind;
}

/** A job's `last_error` is stored as `code: detail`. */
export function splitJobError(text: string | null | undefined): { code: string | null; detail: string } {
	if (!text) return { code: null, detail: '' };
	const m = /^([a-z][a-z0-9_]*):\s?(.*)$/s.exec(text);
	return m ? { code: m[1], detail: m[2] } : { code: null, detail: text };
}

/** The logged-download endpoint of one file. */
export function downloadPath(project: string, file: string): string {
	return `/api/projects/${encodeURIComponent(project)}/files/${encodeURIComponent(file)}/download`;
}

interface ThumbSource {
	rendition?: string;
	url: string;
	content_type: string;
	width?: number | null;
}

/** A small picture for a list row: the thumbnail rendition, the poster, else the narrowest image. */
export function thumbnailSource(m: { poster?: { url: string } | null; sources: ThumbSource[] }): string | null {
	const thumb = m.sources.find((s) => s.rendition === 'image_thumb');
	if (thumb) return thumb.url;
	if (m.poster?.url) return m.poster.url;
	const images = m.sources
		.filter((s) => s.content_type.startsWith('image/'))
		.sort((a, b) => (a.width ?? Infinity) - (b.width ?? Infinity));
	return images[0]?.url ?? null;
}
