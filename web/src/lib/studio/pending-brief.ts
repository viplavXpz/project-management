/**
 * The brief's files chosen on "New project" before the project exists: handed over in memory to the
 * project page, which sends them. Nothing is kept on the device.
 */
let pending: { projectId: string; files: File[] } | null = null;

export function keepBrief(projectId: string, files: File[]) {
	pending = files.length > 0 ? { projectId, files } : null;
}

/** The files for this project, once. */
export function takeBrief(projectId: string): File[] {
	if (pending?.projectId !== projectId) return [];
	const files = pending.files;
	pending = null;
	return files;
}
