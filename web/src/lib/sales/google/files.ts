/**
 * The files an email template carries (17 Dec 2026: the brochure is the "Brochure" template with
 * its PDF). The server's rules (`domain::sales::google::files`) said in the screen's words, so the
 * settings page refuses a file before it is uploaded. Free of Svelte for the unit tests.
 *
 * Gmail takes 25 MB in one email, and a file grows by a third on the way: one file up to 15 MB, a
 * template's files together up to 17 MB (review, 17 Dec: 18 MB came to about 25.8 MB encoded).
 */
import type { TemplateFile } from './types';

export const FILE_MAX = 15 * 1024 * 1024;
export const TEMPLATE_MAX = 17 * 1024 * 1024;
export const MAX_FILES = 10;

/** What the file picker offers: PDFs, Word, Excel, PowerPoint and pictures. */
export const ACCEPT = '.pdf,.docx,.xlsx,.pptx,.doc,.xls,.ppt,.png,.jpg,.jpeg,.gif,.webp';

const EXTENSIONS = ACCEPT.split(',').map((e) => e.slice(1));

/** "1.2 MB", "340 KB". */
export function sizeText(bytes: number): string {
	return bytes < 1024 * 1024 ? `${Math.max(1, Math.round(bytes / 1024))} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

/** Why `file` cannot go on a template that already has `existing`, or null. */
export function fileProblem(file: { name: string; size: number }, existing: TemplateFile[]): string | null {
	const ext = file.name.includes('.') ? file.name.split('.').pop()!.toLowerCase() : '';
	if (!EXTENSIONS.includes(ext)) return `${file.name} cannot be sent. Add a PDF, a Word, Excel or PowerPoint file, or a picture.`;
	if (file.size > FILE_MAX) return `${file.name} is larger than 15 MB.`;
	if (existing.length >= MAX_FILES) return `A template has ${MAX_FILES} files at most.`;
	const total = existing.reduce((n, f) => n + f.bytes, 0) + file.size;
	if (total > TEMPLATE_MAX) return `Together the files would be ${sizeText(total)}. Gmail sends 17 MB of files at most in one email.`;
	return null;
}

/** The server's refusals of an upload, in the screen's words. */
export const UPLOAD_MESSAGES: Record<string, string> = {
	unsupported_file: 'That file cannot be sent. Add a PDF, a Word, Excel or PowerPoint file, or a picture.',
	too_large: 'The file is larger than 15 MB.',
	too_many_files: `A template has ${MAX_FILES} files at most.`,
	files_too_large: 'Together the files would be more than Gmail sends in one email (17 MB).'
};

/** "Brochure.pdf (1.2 MB)". */
export function fileLabel(f: TemplateFile): string {
	return `${f.file_name} (${sizeText(f.bytes)})`;
}

/** Where a file of a template opens (a short-lived link, from the server). */
export function fileHref(templateId: string, fileId: string): string {
	return `/api/sales/email/templates/${templateId}/files/${fileId}`;
}
