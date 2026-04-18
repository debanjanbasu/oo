export type ShareRoute =
  | { kind: 'contact'; username: string; dhtKey: string; legacy: boolean }
  | { kind: 'pairing'; payload: string; legacy: boolean };

export type ShareRouteLocation = Pick<Location, 'pathname' | 'hash'>;

const CONTACT_ROUTE = 'c';
const PAIRING_ROUTE = 'p';

function safeDecode(segment: string): string {
  try {
    return decodeURIComponent(segment);
  } catch {
    return segment;
  }
}

function parseRouteParts(parts: string[], legacy: boolean): ShareRoute | null {
  if (parts[0] === CONTACT_ROUTE && parts.length >= 3) {
    return {
      kind: 'contact',
      username: safeDecode(parts[1]),
      dhtKey: safeDecode(parts[2]),
      legacy,
    };
  }
  if (parts[0] === PAIRING_ROUTE && parts.length >= 2) {
    return {
      kind: 'pairing',
      payload: safeDecode(parts[1]),
      legacy,
    };
  }
  return null;
}

function base64UrlEncode(value: string): string {
  return btoa(value).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

export function parseShareRoute(locationLike: ShareRouteLocation): ShareRoute | null {
  const pathRoute = parseRouteParts(locationLike.pathname.split('/').filter(Boolean), false);
  if (pathRoute) {
    return pathRoute;
  }

  const fragment = locationLike.hash.startsWith('#') ? locationLike.hash.slice(1) : '';
  return parseRouteParts(fragment.split('/').filter(Boolean), true);
}

export function buildContactIdentity(username: string, dhtKey: string): string {
  return `oo:${username}#${dhtKey}`;
}

export function buildContactDeepLink(username: string, dhtKey: string): string {
  return `oo://chat?data=${base64UrlEncode(`${username}|${dhtKey}`)}`;
}

export function buildPairingDeepLink(payload: string): string {
  return `oo://pair?data=${encodeURIComponent(payload)}`;
}
