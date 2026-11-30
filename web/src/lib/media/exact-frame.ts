/**
 * Exact paused frames (D29). A browser's <video> may show a neighbouring frame after a seek
 * (decoders round, iOS reports millisecond times). While the player is paused or stepping, this
 * decodes frame N itself with WebCodecs, through Mediabunny over the signed proxy URL (ranged
 * reads), from the GOP's key frame forward, and paints it on a canvas over the <video>.
 *
 * Used only when `VideoDecoder` exists and accepts the track (`canDecode`, which asks
 * `VideoDecoder.isConfigSupported`); otherwise, and on any error or a decode slower than
 * 1.5 s, the native frame stays. Mediabunny is loaded on first use, so pages without video
 * never download it.
 */
import { gopFrames, seekTime, type Fps } from './frames';

/** The longest a frame may take to decode before the native frame is kept. */
export const EXACT_TIMEOUT_MS = 1500;

/** The first frame of the GOP that frame `n` decodes from (the proxies' GOP is round(fps / 2)). */
export function gopStart(n: number, fps: Fps): number {
	const gop = gopFrames(fps);
	return Math.floor(Math.max(0, n) / gop) * gop;
}

/** What the demuxer and decoder give (Mediabunny underneath; replaced in unit tests). */
export interface FrameSource {
	/** Whether this browser can decode the track. */
	canDecode(): Promise<boolean>;
	/** Paint the frame shown at `time` seconds; false when there is none. */
	draw(time: number, canvas: HTMLCanvasElement): Promise<boolean>;
	dispose(): void;
}

export interface ExactFrames {
	/** Paint frame `n`: true when the canvas now shows exactly it. */
	draw(n: number, canvas: HTMLCanvasElement): Promise<boolean>;
	/** Read from another URL (a refreshed manifest or another quality) from now on. */
	setUrl(url: string): void;
	dispose(): void;
}

export interface ExactDeps {
	load?: (url: string) => Promise<FrameSource>;
}

async function mediabunnySource(url: string): Promise<FrameSource> {
	const mb = await import('mediabunny');
	const input = new mb.Input({ source: new mb.UrlSource(url), formats: mb.ALL_FORMATS });
	try {
		const track = await input.getPrimaryVideoTrack();
		if (!track) throw new Error('no video track');
		const sink = new mb.CanvasSink(track, { poolSize: 2 });
		return {
			canDecode: () => track.canDecode(),
			async draw(time, canvas) {
				const wrapped = await sink.getCanvas(time);
				if (!wrapped) return false;
				const source = wrapped.canvas;
				if (canvas.width !== source.width) canvas.width = source.width;
				if (canvas.height !== source.height) canvas.height = source.height;
				const g = canvas.getContext('2d');
				if (!g) return false;
				g.drawImage(source, 0, 0);
				return true;
			},
			dispose: () => input.dispose()
		};
	} catch (e) {
		input.dispose();
		throw e;
	}
}

function withTimeout<T>(p: Promise<T>, ms: number, fallback: T): Promise<T> {
	return new Promise((resolve) => {
		const t = setTimeout(() => resolve(fallback), ms);
		p.then(
			(v) => {
				clearTimeout(t);
				resolve(v);
			},
			() => {
				clearTimeout(t);
				resolve(fallback);
			}
		);
	});
}

/** Exact frames for one video, or null when this browser cannot (or the file will not) decode. */
export async function createExactFrames(
	url: string,
	fps: Fps,
	frameCount: number,
	deps: ExactDeps = {}
): Promise<ExactFrames | null> {
	if (typeof globalThis.VideoDecoder === 'undefined') return null;
	const load = deps.load ?? mediabunnySource;
	let source: FrameSource;
	try {
		source = await load(url);
		if (!(await source.canDecode())) {
			source.dispose();
			return null;
		}
	} catch {
		return null;
	}
	let current: Promise<FrameSource | null> = Promise.resolve(source);
	let disposed = false;
	let latest = 0;
	return {
		async draw(n, canvas) {
			if (disposed || !(n >= 0 && n < frameCount)) return false;
			const ticket = ++latest;
			const s = await current;
			if (!s || disposed) return false;
			const ok = await withTimeout(s.draw(seekTime(Math.round(n), fps), canvas), EXACT_TIMEOUT_MS, false);
			// A newer request superseded this one: its answer decides.
			return ok && ticket === latest;
		},
		setUrl(next) {
			if (disposed || next === url) return;
			url = next;
			const before = current;
			current = load(next).catch(() => null);
			void before.then((s) => s?.dispose());
		},
		dispose() {
			disposed = true;
			void current.then((s) => s?.dispose());
		}
	};
}
