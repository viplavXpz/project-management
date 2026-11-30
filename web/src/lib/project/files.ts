/**
 * Pure helpers for the Brief and references, Final delivery and Admin → Jobs screens (Plan 3,
 * Task 19). No `$app/*` imports: unit-tested in Node.
 */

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

/** Why a file failed, in plain words (the worker's failure codes). */
const FAILURE: Record<string, string> = {
	corrupt: 'the file that arrived does not match what was sent',
	unsupported_codec: 'this kind of file or codec cannot be read',
	model_invalid: 'the 3D model is not a valid GLB',
	psd_no_composite: 'the PSD was saved without a flattened image',
	file_missing: 'the uploaded file is missing from storage',
	tool_failed: 'processing failed',
	upload_failed: 'the upload did not finish'
};

/** The status of a final master or brief file as shown to the studio. */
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
			return 'Corrupt: the check (SHA-256) failed. Upload it again.';
		case 'rejected':
			return 'Rejected: this file cannot be used. Upload another one.';
		case 'failed': {
			const reason = (failureCode && FAILURE[failureCode]) || 'processing failed';
			return `Failed: ${reason}.`;
		}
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

const JOB_KIND: Record<string, string> = {
	process_video: 'Process video',
	process_image: 'Process image',
	process_model: 'Process 3D model',
	process_final: 'Check final master',
	process_brief: 'Process brief file',
	render_model_poster: 'Render 3D poster',
	expire_uploads: 'Expire old uploads',
	gc_objects: 'Clean up storage'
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
