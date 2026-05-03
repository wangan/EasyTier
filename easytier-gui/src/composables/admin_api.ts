// Minimal `fetch`-based wrapper for the server-side `/api/v1/admin/*` endpoints
// so the Tauri GUI (desktop + Android) can reuse the same admin workflow that
// the Web console exposes.

export interface BindStatus {
  has_any_admin: boolean
  first_bind_token: string | null
}

export interface AdminItem {
  user_id: number
  username: string
  bound_by_user_id: number | null
  bound_by_username: string | null
  bound_at: string
}

export interface PendingClientItem {
  id: number
  machine_id: string
  user_token: string
  hostname: string | null
  device_os: string | null
  easytier_version: string | null
  client_url: string | null
  status: string
  approved_by_user_id: number | null
  approved_by_username: string | null
  approved_at: string | null
  expires_at: string | null
  note: string | null
  created_at: string
  updated_at: string
}

export interface InviteAdminResponse {
  id: number
  token: string
}

function baseUrl(apiHost: string): string {
  return apiHost.replace(/\/+$/, '') + '/api/v1/admin'
}

function md5_browser(input: string): Promise<string> {
  // Lazy-load ts-md5 (present in easytier-gui via easytier-frontend-lib); fall
  // back to a simple string-through if the module is unavailable.
  return import('ts-md5').then(({ Md5 }) => Md5.hashStr(input)).catch(() => input)
}

async function parseError(resp: Response): Promise<Error> {
  let msg = `${resp.status} ${resp.statusText}`
  try {
    const text = await resp.text()
    const j = JSON.parse(text)
    if (j?.message) msg += `: ${j.message}`
    else msg += `: ${text}`
  }
  catch { /* ignore */ }
  return new Error(msg)
}

export class AdminApi {
  constructor(public apiHost: string) {}

  async bind_status(): Promise<BindStatus> {
    const resp = await fetch(`${baseUrl(this.apiHost)}/bind-status`, { credentials: 'include' })
    if (!resp.ok) throw await parseError(resp)
    return resp.json()
  }

  async bind(username: string, password: string, bind_token: string): Promise<void> {
    const hashed = await md5_browser(password)
    const resp = await fetch(`${baseUrl(this.apiHost)}/bind`, {
      method: 'POST',
      credentials: 'include',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ username, password: hashed, bind_token }),
    })
    if (!resp.ok) throw await parseError(resp)
  }

  async list_admins(): Promise<AdminItem[]> {
    const resp = await fetch(`${baseUrl(this.apiHost)}/admins`, { credentials: 'include' })
    if (!resp.ok) throw await parseError(resp)
    return resp.json()
  }

  async invite_admin(max_uses?: number, expires_in_seconds?: number): Promise<InviteAdminResponse> {
    const resp = await fetch(`${baseUrl(this.apiHost)}/invite-admin`, {
      method: 'POST',
      credentials: 'include',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ max_uses, expires_in_seconds }),
    })
    if (!resp.ok) throw await parseError(resp)
    return resp.json()
  }

  async revoke_admin(user_id: number): Promise<void> {
    const resp = await fetch(`${baseUrl(this.apiHost)}/admins/${user_id}/revoke`, {
      method: 'POST',
      credentials: 'include',
    })
    if (!resp.ok) throw await parseError(resp)
  }

  async list_pending(status: string = 'pending'): Promise<PendingClientItem[]> {
    const q = `?status=${encodeURIComponent(status)}`
    const resp = await fetch(`${baseUrl(this.apiHost)}/pending-clients${q}`, { credentials: 'include' })
    if (!resp.ok) throw await parseError(resp)
    return resp.json()
  }

  async approve(id: number, expires_in_seconds?: number | null): Promise<void> {
    const resp = await fetch(`${baseUrl(this.apiHost)}/pending-clients/${id}/approve`, {
      method: 'POST',
      credentials: 'include',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ expires_in_seconds: expires_in_seconds ?? undefined }),
    })
    if (!resp.ok) throw await parseError(resp)
  }

  async reject(id: number): Promise<void> {
    const resp = await fetch(`${baseUrl(this.apiHost)}/pending-clients/${id}/reject`, {
      method: 'POST',
      credentials: 'include',
    })
    if (!resp.ok) throw await parseError(resp)
  }

  async revoke_approval(id: number): Promise<void> {
    const resp = await fetch(`${baseUrl(this.apiHost)}/pending-clients/${id}/revoke`, {
      method: 'POST',
      credentials: 'include',
    })
    if (!resp.ok) throw await parseError(resp)
  }

  async delete_pending(id: number): Promise<void> {
    const resp = await fetch(`${baseUrl(this.apiHost)}/pending-clients/${id}`, {
      method: 'DELETE',
      credentials: 'include',
    })
    if (!resp.ok) throw await parseError(resp)
  }

  async create_join_url(label?: string): Promise<{ user_token: string, username: string }> {
    const resp = await fetch(`${baseUrl(this.apiHost)}/join-urls`, {
      method: 'POST',
      credentials: 'include',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(label ? { label } : {}),
    })
    if (!resp.ok) throw await parseError(resp)
    return resp.json()
  }
}

/**
 * Build the easytier-web base URL (https://host[:port]) from a
 * `config_server_url` like `udp://1.2.3.4:22020/tok`. Falls back to the
 * original string if parsing fails.
 */
export function apiHostFromConfigServer(configServerUrl: string): string {
  try {
    const u = new URL(configServerUrl)
    const scheme = u.protocol.startsWith('ws') ? u.protocol.replace('wss:', 'https:').replace('ws:', 'http:') : 'http:'
    const port = u.port || '11211'
    return `${scheme}//${u.hostname}:${port}`
  }
  catch {
    return configServerUrl
  }
}
