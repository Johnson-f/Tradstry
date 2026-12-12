const SECTIONS: Array<[prefix: string, title: string]> = [
  ['/settings', 'Settings'],
  ['/tax', 'Realized gains'],
]

export type WorkspaceSection = 'home' | 'journal' | 'playbooks'

export function workspaceSection(pathname: string): WorkspaceSection {
  if (/^\/w\/[^/]+\/playbooks(\/|$)/.test(pathname)) return 'playbooks'
  if (pathname === '/app' || /^\/w\/[^/]+\/?$/.test(pathname)) return 'home'
  return 'journal'
}

const SECTION_ROUTES = {
  home: '/w/$workspaceId',
  journal: '/w/$workspaceId/journal',
  playbooks: '/w/$workspaceId/playbooks',
} as const

/** Keep the selected workspace and section when navigating. */
export function workspaceLocation(workspaceId?: string, section: WorkspaceSection = 'journal') {
  if (!workspaceId) return { to: section === 'home' ? ('/app' as const) : ('/brokerage' as const) }
  return { to: SECTION_ROUTES[section], params: { workspaceId } }
}

export function pageTitle(pathname: string): string {
  const section = workspaceSection(pathname)
  if (section === 'home') return 'Dashboard'
  if (section === 'playbooks') return 'Playbooks'
  const match = SECTIONS.find(([prefix]) => pathname === prefix || pathname.startsWith(`${prefix}/`))
  return match ? match[1] : 'Journal'
}
