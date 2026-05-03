// Parse and route `easytier://` deep links that the server-side admin
// console generates.
//
// Supported URL shapes:
//   easytier://bind-admin?server=<encoded-url>&token=<bind-token>
//   easytier://join?server=<encoded-url>&token=<user-token>&label=<name>

export type EasytierUrl =
  | { kind: 'bind-admin'; server: string; token: string }
  | { kind: 'join'; server: string; token: string; label?: string }

/**
 * Parse a raw string that may (or may not) be an easytier:// URL.
 * Returns null for any unsupported or malformed input.
 */
export function parseEasytierUrl(raw: string | null | undefined): EasytierUrl | null {
  if (!raw) return null
  const trimmed = raw.trim()
  if (!trimmed.startsWith('easytier://')) return null

  let url: URL
  try {
    url = new URL(trimmed)
  }
  catch {
    return null
  }

  const server = url.searchParams.get('server')
  const token = url.searchParams.get('token')
  if (!server || !token) return null

  // URL.hostname lowercases the host.
  const host = url.hostname
  if (host === 'bind-admin') {
    return { kind: 'bind-admin', server, token }
  }
  if (host === 'join') {
    const label = url.searchParams.get('label') || undefined
    return { kind: 'join', server, token, label }
  }
  return null
}

/**
 * Build a `udp://<host>/<token>` style `config_server_url` that EasyTier's
 * heartbeat path understands. The `server` parameter from a /join URL is
 * expected to already be a full URL (e.g. `udp://1.2.3.4:22020`); we just
 * append the token as a path segment.
 */
export function joinUrlToConfigServer(server: string, token: string): string {
  try {
    const u = new URL(server)
    // Overwrite any existing path with the token.
    u.pathname = `/${encodeURIComponent(token)}`
    return u.toString()
  }
  catch {
    // Fall back to naive string concatenation.
    const sep = server.endsWith('/') ? '' : '/'
    return `${server}${sep}${token}`
  }
}
