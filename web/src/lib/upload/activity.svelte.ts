/**
 * Which versions have files still on their way from this browser, so a draft is never offered
 * for sharing before every file has arrived (critique M2). AddFiles writes it; ShareBar and the
 * versions list read it. It only knows this browser's uploads: a draft whose files come from
 * another tab or device is still held back by the server's own rule (every file ready).
 */
const state = $state<Record<string, { files: number; percent: number; label: string }>>({});

export const uploadActivity = {
	set(versionId: string, files: number, percent: number, label: string) {
		if (files <= 0) delete state[versionId];
		else state[versionId] = { files, percent, label };
	},
	clear(versionId: string) {
		delete state[versionId];
	},
	/** `{ files, percent, label }` while files of this version are still arriving, else null. */
	get(versionId: string) {
		return state[versionId] ?? null;
	}
};
