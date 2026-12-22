/**
 * Talks to inkubator-server. Every change to the collection goes through
 * `runCommand`, which sends the revision it was based on; the server refuses it
 * with a conflict if the collection changed in the meantime.
 */
import { createPasskey, deviceName, usePasskey, type CreationOptions, type RequestOptions } from './passkeys';
import type { BackupFile } from './types/BackupFile';
import type { Collection } from './types/Collection';
import type { Command } from './types/Command';
import type { PublicCollection } from './types/PublicCollection';
import type { UpdateStatus } from './types/UpdateStatus';

export type Loaded = { collection: Collection; revision: string };
export type PhotoSection = 'pens' | 'inks' | 'swatches';

/** An error reported by the server, with its machine-readable code. */
export class ApiError extends Error {
  constructor(
    readonly status: number,
    readonly code: string,
    message: string,
    readonly body: Record<string, unknown> = {},
  ) {
    super(message);
    this.name = 'ApiError';
  }

  get isConflict() {
    return this.code === 'conflict';
  }
  get isUnauthorized() {
    return this.status === 401;
  }
  /** Validation problems listed by the server for `invalid` errors. */
  get problems(): string[] {
    const problems = this.body.problems;
    return Array.isArray(problems) ? problems.map(String) : [];
  }
}

/** Called whenever the server says the session has expired. */
let onUnauthorized: () => void = () => {};
export function setUnauthorizedHandler(handler: () => void) {
  onUnauthorized = handler;
}

async function request<T>(path: string, init: RequestInit = {}): Promise<T> {
  let response: Response;
  try {
    response = await fetch(path, { credentials: 'same-origin', ...init });
  } catch {
    throw new ApiError(0, 'offline', 'Could not reach the server. Check your connection.');
  }
  if (!response.ok) {
    let body: Record<string, unknown> = {};
    try {
      body = await response.json();
    } catch {
      /* not JSON */
    }
    const error = new ApiError(
      response.status,
      typeof body.code === 'string' ? body.code : 'error',
      typeof body.message === 'string' ? body.message : `Request failed (${response.status}).`,
      body,
    );
    if (error.isUnauthorized && !path.startsWith('/auth/')) onUnauthorized();
    throw error;
  }
  return (await response.json()) as T;
}

function json(method: string, body: unknown): RequestInit {
  return {
    method,
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  };
}

// ---------- session ----------

/** Whether this browser is signed in, and whether a passkey exists for the address it is on. */
export async function getSession(): Promise<{ signed_in: boolean; has_passkey: boolean }> {
  return request('/auth/session');
}

/** Asks this device for a passkey and signs in with it. */
export async function signInWithPasskey(): Promise<void> {
  const prompt = await request<Prompt<RequestOptions>>('/auth/passkey/start', { method: 'POST' });
  const credential = await usePasskey(prompt.options);
  await request('/auth/passkey/finish', json('POST', { ceremony: prompt.ceremony, credential }));
}

export async function logout(): Promise<void> {
  await request('/auth/logout', { method: 'POST' });
}

// ---------- passkeys ----------

/** A passkey prompt from the server; `ceremony` goes back with the answer. */
type Prompt<T> = { ceremony: string; options: T };

export type PasskeyInfo = {
  id: string;
  name: string;
  /** The host name it works at. */
  site: string;
  created_at: number;
  last_used_at: number | null;
};

export async function listPasskeys(): Promise<PasskeyInfo[]> {
  return request('/api/passkeys');
}

/**
 * Has this device make a passkey for the address it is on, and stores it.
 * Signed out, that takes a setup code; the passkey then signs in.
 */
export async function addPasskey(setupCode?: string): Promise<PasskeyInfo> {
  const [path, proof] = setupCode === undefined ? ['/api/passkeys', {}] : ['/auth/setup', { code: setupCode }];
  const prompt = await request<Prompt<CreationOptions>>(`${path}/start`, json('POST', proof));
  const credential = await createPasskey(prompt.options);
  return request(`${path}/finish`, json('POST', { ...proof, ceremony: prompt.ceremony, credential, name: deviceName() }));
}

/** Removes a passkey, signing out devices that used it; returns those left. */
export async function removePasskey(id: string): Promise<PasskeyInfo[]> {
  return request(`/api/passkeys/${encodeURIComponent(id)}`, { method: 'DELETE' });
}

export async function getAppInfo(): Promise<{ version: string }> {
  return request('/api/app-info');
}

/** The running version and whether a newer release is out. Signed in only. */
export async function getUpdateStatus(): Promise<UpdateStatus> {
  return request('/api/update');
}

// ---------- collection ----------

export async function getCollection(): Promise<Loaded> {
  return request('/api/collection');
}

export type CommandResult = Loaded & { retired_photos: string[] };

export async function runCommand(command: Command, revision: string): Promise<CommandResult> {
  return request('/api/commands', json('POST', { command, revision }));
}

// ---------- photos ----------

/** Uploads a photo; the server converts it and returns its stored path. */
export async function uploadPhoto(section: PhotoSection, file: Blob, name = ''): Promise<string> {
  const query = new URLSearchParams({ name });
  const { path } = await request<{ path: string }>(`/api/uploads/${section}?${query}`, {
    method: 'POST',
    headers: { 'Content-Type': file.type || 'application/octet-stream' },
    body: file,
  });
  return path;
}

export async function photoFromUrl(section: PhotoSection, url: string, name = ''): Promise<string> {
  const { path } = await request<{ path: string }>(
    `/api/uploads/${section}/from-url`,
    json('POST', { url, name }),
  );
  return path;
}

export async function findInkswatch(query: string): Promise<{ image_url: string; ink_name: string }> {
  return request(`/api/inkswatch?${new URLSearchParams({ query })}`);
}

const encodePath = (path: string) => path.split('/').map(encodeURIComponent).join('/');

/** Visitors load photos from the public routes, which serve only what they may see. */
let publicPhotos = false;
export function usePublicPhotos(on: boolean) {
  publicPhotos = on;
}

/** URL of a stored photo, from the routes that fit who is looking. */
export function photoUrl(path: string, thumb = false): string {
  return `/${publicPhotos ? 'public' : 'api'}/${thumb ? 'thumbs' : 'photos'}/${encodePath(path)}`;
}

// ---------- backups ----------

export type Backups = {
  scheduled: BackupFile[];
  /** Why the last scheduled backup failed, until one succeeds. */
  problem: string | null;
  /** Photos the collection names whose files are gone. */
  missing_photos: string[];
};

export async function listBackups(): Promise<Backups> {
  return request('/api/backups');
}

/** Download link for a full backup (zip). */
export const exportUrl = '/api/backups/export';

/** Replaces the collection with a backup. The server keeps a safety backup first. */
export async function restoreBackup(
  file: Blob,
  revision: string,
): Promise<Loaded & { /** Photos that can't be read, restored as they were. */ damaged_photos: string[] }> {
  return request(`/api/backups/restore?${new URLSearchParams({ revision })}`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/zip' },
    body: file,
  });
}

// ---------- showcase ----------

export async function getPublic(): Promise<PublicCollection> {
  return request('/api/public');
}
