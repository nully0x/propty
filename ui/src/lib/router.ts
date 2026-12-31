export type Route =
  | { name: 'home' }
  | { name: 'signup' }
  | { name: 'login'; next: string | null }
  | { name: 'accept'; token: string | null }
  | { name: 'account' }
  | { name: 'projects'; workspaceId: string }
  | { name: 'project'; projectId: string }
  | { name: 'assets'; workspaceId: string }
  | { name: 'asset'; assetId: string };

const UUID = '[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}';

export function resolve(pathname: string, search: string): Route {
  switch (pathname) {
    case '/signup':
      return { name: 'signup' };
    case '/account':
      return { name: 'account' };
    case '/login':
      return { name: 'login', next: new URLSearchParams(search).get('next') };
    case '/accept':
      return { name: 'accept', token: new URLSearchParams(search).get('token') };
    default: {
      const projects = pathname.match(new RegExp(`^/workspaces/(${UUID})/projects$`));
      if (projects) return { name: 'projects', workspaceId: projects[1] };
      const assets = pathname.match(new RegExp(`^/workspaces/(${UUID})/assets$`));
      if (assets) return { name: 'assets', workspaceId: assets[1] };
      const project = pathname.match(new RegExp(`^/projects/(${UUID})$`));
      if (project) return { name: 'project', projectId: project[1] };
      const asset = pathname.match(new RegExp(`^/assets/(${UUID})$`));
      if (asset) return { name: 'asset', assetId: asset[1] };
      return { name: 'home' };
    }
  }
}

export function current(): Route {
  return resolve(window.location.pathname, window.location.search);
}

export function navigate(path: string, replace = false): void {
  if (replace) {
    window.history.replaceState(null, '', path);
  } else {
    window.history.pushState(null, '', path);
  }
  window.dispatchEvent(new Event('navigated'));
}
