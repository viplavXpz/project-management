/**
 * The entry of the render service's viewer bundle (`scripts/build-viewer-core.mjs`): exactly the
 * viewer core and the look builders the browser runs, so posters and pin snapshots look like
 * what people see. Never imported by the app.
 */
export { createViewer } from './core';
export { buildEnvironment } from './looks';
