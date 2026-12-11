/** What {@link uploadToNewServer} needs from the worker's settings and the core. */
export type UploadDeps = {
  getServer(): Promise<string | null>;
  /** `null` removes the setting. */
  setServer(server: string | null): Promise<void>;
  /** The core's `uploadToServer` to the new server. */
  upload(): Promise<unknown>;
  /** The core's pending upload (its server), read after a failure. */
  pendingUpload(): Promise<string | null>;
};

/**
 * Uploads this device's tasks to `server` and makes it the server setting. The setting is stored first: the core
 * rebuilds the replica before it sends anything, so after a failure the next sync must go to `server` (where the core
 * retries the upload), never to the old one. If the core refused before anything changed (it has no pending upload
 * for `server`), the old setting is put back.
 */
export async function uploadToNewServer(deps: UploadDeps, server: string): Promise<void> {
  const previous = await deps.getServer();
  await deps.setServer(server);
  try {
    await deps.upload();
  } catch (e) {
    let pending: string | null = server; // when unsure, keep the new server: the core refuses the old one anyway
    try {
      pending = await deps.pendingUpload();
    } catch (readError) {
      console.error("prio worker: cannot read the pending upload", readError);
    }
    if (pending !== server) await deps.setServer(previous);
    throw e;
  }
}
