/**
 * UX-03: Detects restricted in-app browsers / WebViews (YouTube, Instagram, Facebook, TikTok, etc.)
 * where Google Sign-In or payment redirects may be blocked, so the UI can guide the visitor
 * to open the store in an external browser without ever embedding session tokens in URLs.
 */
const RESTRICTED_WEBVIEW_PATTERNS = [
  /YouTube/i,
  /Instagram/i,
  /FBAN|FBAV|FB_IAB/i,
  /TikTok|musical_ly/i,
  /Line\//i,
  /;\s*wv\)/i,
];

export function isRestrictedInAppWebView(userAgent?: string): boolean {
  const ua =
    userAgent ?? (typeof navigator !== 'undefined' ? navigator.userAgent ?? '' : '');
  if (!ua) {
    return false;
  }
  return RESTRICTED_WEBVIEW_PATTERNS.some((pattern) => pattern.test(ua));
}
