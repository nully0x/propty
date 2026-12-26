export type Route =
  | { name: 'home' }
  | { name: 'signup' }
  | { name: 'login'; next: string | null }
  | { name: 'accept'; token: string | null }
  | { name: 'account' };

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
    default:
      return { name: 'home' };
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
